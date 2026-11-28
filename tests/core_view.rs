//! The viewer's core methods (`core::Viewer`): each test feeds keys, replies or timers and checks the effects and
//! the state, as `src/mac/viewer.rs` did it at the base of Task 9 (row 1, toasts, keys, find, and the pointer
//! scripts' turn at the lock). A draw that places its tiles shows as `common::drew(t)` (`common::fold_draws`).
mod common;

use peek::base::ansi;
use peek::base::geom::{Geometry, Viewport, TERMINAL_BUDGET};
use peek::base::input::{Input, Key};
use peek::base::model::{Action, FindQuery, Item, Mode, SelOp};
use peek::base::platform::Payload;
use peek::core::ext::jobs::NUDGE_JS;
use peek::core::history::Place;
use common::{drew, fold_draws};
use peek::core::lock::{Lock, RelayoutReq};
use peek::core::pointer::Job;
use peek::core::row1::{self, Row1};
use peek::core::theme_state::AfterAsk;
use peek::core::{AfterTile, Effect, Event, Fallback, Measure, OpenAsk, Relayout, Reply, Timer, Viewer};
use peek::services::script;

const G: Geometry = Geometry { cols: 120, rows: 40, cell_w: 10, cell_h: 20 };

/// Document `name`, in a folder no file is in.
fn item(name: &str) -> Item {
    let path = common::nowhere().join(name);
    Item { label: path.display().to_string(), path: Some(path), url: None, line: None }
}

/// A 120 x 40 pane of 10 x 20 px cells at dpr 2 and page zoom 150 %, showing `notes.md` (page load 1, done at 0 ms),
/// 4000 CSS px tall (600 rows), at its top, its tiles captured. Neither the document nor the session folder exists.
fn shown() -> Viewer {
    let vp = Viewport { g: G, dpr: 2.0, zoom: 150, doc_h: 4000.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    let mut v = Viewer::new(vp, common::nowhere().join("session"), 500.0, false);
    v.doc.item = Some(item("notes.md"));
    v.doc.title = "notes.md".into();
    peek::core::begin_page(&mut v.doc, &mut v.tiles);
    v.doc.loaded = true;
    v.tiles.ready.extend(0..5);
    v
}

/// The open of `item` in `mode`, asked for with token `token`: it measures the pane first.
fn opens(item: Item, mode: Mode, keep_top: Option<u64>, token: u64) -> Vec<Effect> {
    vec![Effect::Measure(Measure::Open(OpenAsk { item, mode, keep_top, token, tries: 0 }))]
}

#[test]
fn toast_timer_for_an_earlier_toast_does_nothing() {
    let mut v = shown();
    let fx = fold_draws(v.toast("\u{25cf} Screenshot saved".into(), 100.0));
    let [d, Effect::After(5000, first)] = fx.as_slice() else { panic!("{fx:?}") };
    assert_eq!(d, &drew(100.0));
    let first = first.clone();
    let fx = fold_draws(v.toast_for("\u{25cf} Copied to clipboard".into(), 2000, 200.0));
    let [d, Effect::After(2000, second)] = fx.as_slice() else { panic!("{fx:?}") };
    assert_eq!(d, &drew(200.0));
    let second = second.clone();
    assert_ne!(first, second);
    // the first toast's time is up while the second stands: nothing happens
    assert_eq!(v.timer(first, 5100.0), vec![]);
    assert_eq!(v.last.toast.as_ref().map(|t| t.text.as_str()), Some("\u{25cf} Copied to clipboard"));
    // the second's: its row is cleared and the page drawn there again
    let back_to_page = vec![Effect::Write(ansi::clear_row(40)), drew(2200.0)];
    assert_eq!(fold_draws(v.timer(second.clone(), 2200.0)), back_to_page);
    assert!(v.last.toast.is_none());
    // run again, it ends nothing
    assert_eq!(v.timer(second, 2300.0), vec![]);
}

#[test]
fn a_click_on_the_toast_ends_it_and_its_timer_then_does_nothing() {
    let mut v = shown();
    let fx = v.toast("\u{25cf} Copied to clipboard".into(), 0.0);
    let Some(Effect::After(_, timer)) = fx.last().cloned() else { panic!("{fx:?}") };
    assert_eq!(fold_draws(v.end_toast(10.0)), vec![Effect::Write(ansi::clear_row(40)), drew(10.0)]);
    assert!(v.last.toast.is_none());
    assert_eq!(v.timer(timer, 5000.0), vec![]);
}

#[test]
fn keys_map_to_actions_through_bar_items() {
    let t = 50.0;
    let key = |k: Key| shown().on_key(k, t, t);
    let notes = item("notes.md");
    assert_eq!(key(Key::Char('v')), opens(notes.clone(), Mode::Source, None, 1));
    // `o` opens the browser copy; `notes.md` does not exist here, so herdr is told why (the copy itself:
    // tests/core_pointer.rs)
    assert!(matches!(key(Key::Char('o')).as_slice(), [Effect::Notify(_)]));
    // `s` starts a screenshot at once, its line probe at the view's top
    let fx = key(Key::Char('s'));
    let line = script::top_source_line(0.0);
    assert!(matches!(fx.as_slice(), [Effect::Eval(js, Reply::ShotLine { .. }), ..] if *js == line), "{fx:?}");
    assert_eq!(key(Key::Char('q')), vec![Effect::Quit]);
    // `=` is `+` without shift; a zoom starts its relayout at once and keeps the zoom for the next viewer
    let zooms = [('+', Action::ZoomIn), ('=', Action::ZoomIn), ('-', Action::ZoomOut), ('0', Action::ZoomReset)];
    for (c, action) in zooms {
        let zoom = row1::zoom_for(action, 150);
        let fx = key(Key::Char(c));
        let [Effect::SaveZoom(saved), Effect::Eval(_, Reply::ScrollAnchor(r)), ..] = fx.as_slice() else {
            panic!("{fx:?}")
        };
        assert_eq!((Some(*saved), r.req), (zoom, RelayoutReq { zoom, resize: false }), "{c}");
    }
    // a few lines, and a screen: the rows the page shows (39) less two
    let scrolled = |k: Key| {
        let mut v = shown();
        v.vp.view_top = 100;
        let fx = fold_draws(v.on_key(k, t, t));
        (fx, v.vp.view_top)
    };
    assert_eq!(scrolled(Key::Char('j')), (vec![drew(t)], 103));
    assert_eq!(scrolled(Key::Up), (vec![drew(t)], 97));
    assert_eq!(scrolled(Key::Char(' ')), (vec![drew(t)], 137));
    assert_eq!(scrolled(Key::PageUp), (vec![drew(t)], 63));

    // reload takes its open token at the press (decision 8), then asks the terminal for its colours
    let mut v = shown();
    let fx = v.on_key(Key::Char('r'), t, t);
    let place = Place { item: notes.clone(), mode: Mode::Rendered, top: 0 };
    let deadline = Effect::After(300, Timer::AskDeadline { id: 1 });
    assert_eq!(fx, vec![Effect::Write(ansi::color_query()), Effect::ReadFonts(1), deadline]);
    assert_eq!(v.theme.asker.waiters, vec![AfterAsk::Reload { place: Some(place), token: Some(1) }]);
    assert_eq!(v.doc.asked, 1);

    // `/` opens the find row and draws it
    let mut v = shown();
    let fx = v.on_key(Key::Char('/'), t, t);
    assert!(v.row1.find().is_some());
    assert!(matches!(fx.as_slice(), [Effect::Write(_)]), "{fx:?}");

    // `h` and Backspace go back when there is somewhere to go
    let mut v = shown();
    assert_eq!(v.on_key(Key::Char('h'), t, t), vec![]);
    v.history.push(Place { item: item("a.md"), mode: Mode::Source, top: 7 });
    let open = opens(item("a.md"), Mode::Source, Some(7), 1);
    // the bar loses Back (drawn at once), then the place left opens
    let fx = v.on_key(Key::Backspace, t, t);
    assert!(matches!(fx.as_slice(), [Effect::Write(_), o] if *o == open[0]), "{fx:?}");
    assert!(v.history.is_empty());

    // Esc closes the zoom row; with a selection it clears that
    let mut v = shown();
    assert!(matches!(v.act(Action::More, t).as_slice(), [Effect::Write(_)]));
    assert!(matches!(v.on_key(Key::Esc, t, t).as_slice(), [Effect::Write(_)]));
    assert_eq!(v.row1.row, Row1::Bar);
    v.sel.has = true;
    let fx = v.on_key(Key::Esc, t, t);
    let clear = Reply::Sel { hold: v.gate.hold, marker: 1, op: SelOp::Clear };
    assert_eq!(fx.first(), Some(&Effect::Eval(script::selection(SelOp::Clear), clear)));
    assert_eq!(v.gate.lock, Lock::Pointer);

    // a digit opens its item of the choice list
    let mut v = shown();
    v.choices.items = vec![item("a.md"), item("b.md")];
    assert_eq!(v.on_key(Key::Char('2'), t, t), opens(item("b.md"), Mode::Rendered, None, 1));
    assert_eq!(v.on_key(Key::Char('3'), t, t), vec![]);
}

#[test]
fn row_clicks_run_the_item_under_the_pointer() {
    let mut v = shown();
    v.draw_bar();
    // the bar without Back: Reload, Find, Source, Browser, More
    assert_eq!(v.row_click(2, 0.0), opens(item("notes.md"), Mode::Source, None, 1));
    assert!(matches!(v.row_click(4, 0.0).as_slice(), [Effect::Write(_)]));
    assert_eq!(v.row1.row, Row1::More);
    // the zoom row: zoom out, zoom in, reset, screenshot, close
    assert_eq!(v.row_click(1, 0.0).first(), Some(&Effect::SaveZoom(160)));
    v.gate.release();
    assert!(matches!(v.row_click(4, 0.0).as_slice(), [Effect::Write(_)]));
    assert_eq!(v.row1.row, Row1::Bar);
    assert_eq!(v.row_click(9, 0.0), vec![]);
}

#[test]
fn find_typing_evals_find_and_moves_to_the_match_row() {
    let mut v = shown();
    v.on_key(Key::Char('/'), 0.0, 0.0);
    let fx = v.on_key(Key::Char('x'), 10.0, 10.0);
    let q = FindQuery { text: "x".into(), ..FindQuery::default() };
    let [Effect::Write(_), Effect::Eval(js, reply)] = fx.as_slice() else { panic!("{fx:?}") };
    assert_eq!(js, &script::find(&q, 0));
    assert_eq!(reply, &Reply::Find { marker: 1, t0: 10.0 });
    // the page answers: two matches, the first current, at 300 CSS px; a typed key starts at the first match again
    let generation = v.tiles.generation;
    let fx = v.replied(reply.clone(), Some("[2,0,300]".into()), 20.0);
    let find = v.row1.find().expect("the find row");
    assert_eq!((find.count, find.index), (2, 0));
    // the match a third of the way down the screen: row 45 at 150 % (300 CSS px x 3 device px / 20 px rows), less 13
    let third = v.view_rows() as u64 / 3;
    assert_eq!(v.vp.view_top, v.vp.row_at(300.0) - third);
    assert_eq!(v.vp.view_top, 45 - 13);
    // the highlights changed the page: tiles again, the bar, then the view, timed from the key (its first tile is
    // captured)
    assert_eq!(v.tiles.generation, generation + 1);
    let [Effect::Write(_), Effect::Eval(js, Reply::TileProbe { tile: 0, then, .. }), .., Effect::After(680, paint)] =
        fx.as_slice()
    else {
        panic!("{fx:?}")
    };
    assert_eq!((js, *then), (&script::scroll_probe(0.0), AfterTile::Draw(10.0)));
    // WebKit paints highlights set in the first 700 ms after a load late: the tiles are captured again then, once the
    // capture under way lets go
    assert_eq!(v.timer(paint.clone(), 700.0), vec![]);
    assert_eq!(v.tiles.generation, generation + 2);
    assert!(v.tiles.dirty);
}

#[test]
fn stale_find_reply_is_dropped() {
    let mut v = shown();
    v.on_key(Key::Char('/'), 0.0, 0.0);
    let fx = v.on_key(Key::Char('x'), 10.0, 10.0);
    let Some(Effect::Eval(_, reply)) = fx.last().cloned() else { panic!("{fx:?}") };
    // another page loads before the answer
    peek::core::begin_page(&mut v.doc, &mut v.tiles);
    v.vp.view_top = 5;
    let (generation, row1) = (v.tiles.generation, v.row1.clone());
    assert_eq!(v.replied(reply, Some("[2,0,300]".into()), 20.0), vec![]);
    assert_eq!((v.vp.view_top, v.tiles.generation, v.row1.clone()), (5, generation, row1));
    // and so is a late repaint for the page that went
    assert_eq!(v.timer(Timer::FindPaint { marker: 1 }, 700.0), vec![]);
}

#[test]
fn find_esc_clears_and_returns_to_the_row_it_came_from() {
    for opened_from in [Row1::Bar, Row1::More] {
        let mut v = shown();
        if opened_from == Row1::More {
            v.act(Action::More, 0.0);
        }
        v.on_key(Key::Char('/'), 0.0, 0.0);
        v.on_key(Key::Char('x'), 10.0, 10.0);
        v.vp.view_top = 32;
        let fx = v.on_key(Key::Esc, 30.0, 30.0);
        assert_eq!(v.row1.row, opened_from);
        let [Effect::Write(_), Effect::Eval(js, reply)] = fx.as_slice() else { panic!("{fx:?}") };
        assert_eq!(js, &script::find_clear());
        assert_eq!(reply, &Reply::FindClear { marker: 1 });
        // the highlights are gone: tiles again, the bar, the view; the view stays where the find left it
        let generation = v.tiles.generation;
        let fx = v.replied(reply.clone(), None, 40.0);
        assert_eq!(v.tiles.generation, generation + 1);
        let [Effect::Write(_), Effect::Eval(_, Reply::TileProbe { then, .. }), ..] = fx.as_slice() else {
            panic!("{fx:?}")
        };
        assert_eq!(*then, AfterTile::Draw(40.0));
        assert_eq!(v.vp.view_top, 32);
    }
}

#[test]
fn find_keys_step_toggle_and_edit() {
    let mut v = shown();
    v.on_key(Key::Char('/'), 0.0, 0.0);
    for c in "ab".chars() {
        v.on_key(Key::Char(c), 0.0, 0.0);
    }
    // Enter and Down step on, Shift+Enter and Up back; each runs the query again from the new index
    for (k, index) in [(Key::Enter, 1), (Key::Down, 2), (Key::ShiftEnter, 1), (Key::Up, 0)] {
        let fx = v.on_key(k.clone(), 0.0, 0.0);
        let q = FindQuery { text: "ab".into(), ..FindQuery::default() };
        let run = Effect::Eval(script::find(&q, index), Reply::Find { marker: 1, t0: 0.0 });
        assert_eq!(fx.last(), Some(&run), "{k:?}");
    }
    // Alt-w turns whole word on; Backspace edits and starts at the first match again
    v.on_key(Key::Alt('w'), 0.0, 0.0);
    v.on_key(Key::Enter, 0.0, 0.0);
    let fx = v.on_key(Key::Backspace, 0.0, 0.0);
    let q = FindQuery { text: "a".into(), word: true, ..FindQuery::default() };
    assert_eq!(fx.last(), Some(&Effect::Eval(script::find(&q, 0), Reply::Find { marker: 1, t0: 0.0 })));
    // page keys fall through to the page
    assert_eq!(fold_draws(v.on_key(Key::PageDown, 0.0, 0.0)), vec![drew(0.0)]);
    assert_eq!(v.vp.view_top, 37);
}

#[test]
fn message_takes_the_page_area_and_forgets_the_tiles() {
    let mut v = shown();
    v.tiles.ready.insert(0);
    let fx = v.message(&["Loading notes.md ...".into()]);
    let expected = format!("{}\x1b[2;1H\x1b[J\x1b[3;3HLoading notes.md ...", ansi::delete_all());
    assert_eq!(fx, vec![Effect::Write(expected)]);
    assert!(v.tiles.ready.is_empty());
}

/// The tile probes (captures begun) among `fx`.
fn probes(fx: &[Effect]) -> Vec<u64> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Eval(_, Reply::TileProbe { tile, .. }) => Some(*tile),
            _ => None,
        })
        .collect()
}

#[test]
fn a_tile_the_terminal_lost_is_captured_again_once_per_view() {
    let mut v = shown();
    let lost = |v: &Viewer, tile: u64| {
        let id = peek::base::geom::image_id(v.tiles.generation, tile);
        Event::Input(Input::Reply(format!("i={id},p=1;ENOENT: image not found")), 9.0)
    };
    // the terminal let go of tile 0 (it freed it for room): it is not ready, and the draw captures it again
    let fx = v.handle(lost(&v, 0), 10.0);
    assert!(!v.tiles.ready.contains(&0));
    assert_eq!(probes(&fx), vec![0]);
    assert!(fx.iter().any(|e| matches!(e, Effect::Log(line, _) if line["ev"] == "kitty-reply")));
    // the capture runs its course (the probe's answer, the snapshot, the pixels to the terminal), and the terminal
    // loses the tile again at the same view: no capture loop
    let probe = fx.iter().find_map(|e| match e {
        Effect::Eval(_, r @ Reply::TileProbe { .. }) => Some(r.clone()),
        _ => None,
    });
    let fx = v.replied(probe.unwrap(), Some("0".into()), 11.0);
    let snap = fx.iter().find_map(|e| match e {
        Effect::Snapshot { reply, out, .. } => Some((reply.clone(), *out)),
        _ => None,
    });
    let (reply, out) = snap.expect("the capture's snapshot");
    let payload = Payload::Shm { name: "peek-shm".into(), w: out.0, h: out.1 };
    let fx = v.snapshotted(reply, Ok(payload), 12.0);
    let id = peek::base::geom::image_id(v.tiles.generation, 0);
    assert!(fx.iter().any(|e| matches!(e, Effect::Transmit(i, _) if *i == id)), "{fx:?}");
    assert!(v.tiles.ready.contains(&0));
    assert_eq!(v.gate.lock, Lock::Free);
    let fx = v.handle(lost(&v, 0), 20.0);
    assert!(probes(&fx).is_empty(), "{fx:?}");
    // a new layout at the same view top may take it again
    v.tiles.invalidate();
    v.tiles.ready.insert(0);
    assert_eq!(probes(&v.handle(lost(&v, 0), 25.0)), vec![0]);
    v.gate.release();
    // and so may another view top
    v.vp.view_top = 3;
    v.tiles.ready.insert(0);
    assert_eq!(probes(&v.handle(lost(&v, 0), 30.0)), vec![0]);
    // an image that is no tile of this layout (a selection strip, an old layout's tile) only logs
    v.gate.release();
    let before = v.tiles.ready.clone();
    let old = peek::base::geom::image_id(v.tiles.generation + 7, 1);
    for id in [5, old] {
        let fx = v.handle(Event::Input(Input::Reply(format!("i={id},p=1;ENOENT: image not found")), 40.0), 40.0);
        assert!(probes(&fx).is_empty(), "{fx:?}");
    }
    assert_eq!(v.tiles.ready, before);
}

#[test]
fn the_status_row_going_clears_its_row() {
    let mut v = shown();
    // it was shown and is gone: the row is cleared first
    let fx = fold_draws(v.redraw_status(true, 5.0));
    assert_eq!(fx, vec![Effect::Write(format!("{}{}", ansi::clear_row(40), ansi::caret(None))), drew(5.0)]);
    // it came: only the draw
    v.last.status = Some("https://example.com".into());
    assert_eq!(fold_draws(v.redraw_status(false, 6.0)), vec![drew(6.0)]);
}

/// Pointer script `job` queued on the shown page and started: it holds the lock; a nudge is due in 100 ms and the
/// watchdog in 5 s.
fn running(job: Job) -> (Viewer, Reply) {
    let mut v = shown();
    v.pointer.push(job);
    let fx = v.next_job();
    let hold = v.gate.hold;
    let [Effect::Eval(_, reply), Effect::After(100, nudge), Effect::After(5000, Timer::Watchdog(watched))] =
        fx.as_slice()
    else {
        panic!("{fx:?}")
    };
    assert_eq!(nudge, &Timer::Nudge { hold });
    assert_eq!(watched, reply);
    assert_eq!(v.gate.lock, Lock::Pointer);
    (v, reply.clone())
}

/// A relayout's first step at the view's top, under lock hold `hold`: its anchor script, nudged after 100 ms, failed
/// after 5 s.
fn anchor_read(hold: u64, relayout: Relayout) -> Vec<Effect> {
    let anchor = Reply::ScrollAnchor(relayout);
    vec![
        Effect::Eval(script::scroll_anchor(0.0), anchor.clone()),
        Effect::After(100, Timer::Nudge { hold }),
        Effect::After(5000, Timer::Watchdog(anchor)),
    ]
}

/// A hover's script, started.
fn hovering() -> (Viewer, Reply) {
    running(Job::Hover { x: 10.0, y: 20.0 })
}

#[test]
fn a_pointer_script_holds_the_lock_until_its_answer() {
    let (mut v, reply) = hovering();
    assert_eq!(reply, Reply::Hit { hold: v.gate.hold, marker: 1, click: false });
    // a capture meanwhile does not get the lock, and the draw that wanted it is owed; a relayout waits in it
    assert!(!v.gate.try_take(Lock::Capture(0)));
    v.tiles.dirty = true;
    let req = RelayoutReq { zoom: Some(110), resize: false };
    v.gate.request_relayout(req);
    // the answer: the lock goes, the relayout starts, the status row shows the link (its draw owed to the relayout),
    // then what was held up
    let answer = Some("\"file:///tmp/a.md\"".to_string());
    let fx = v.replied(reply, answer, 30.0);
    let relayout = Relayout { hold: v.gate.hold, req, fallback: Fallback::Keep, marker: 1, t0: 30.0, anchor: None };
    assert_eq!(fx, [anchor_read(v.gate.hold, relayout), vec![Effect::PointerDone]].concat());
    assert_eq!(v.last.status.as_deref(), Some("file:///tmp/a.md"));
    assert_eq!(v.gate.lock, Lock::Relayout(req));
    // once the lock is free, the owed draw runs, then the next script; with nothing owed the tiles around the view
    // are fetched
    v.gate.release();
    assert_eq!(fold_draws(v.pointer_done(40.0)), vec![drew(40.0)]);
    assert_eq!(v.pointer_done(50.0), vec![Effect::After(40, Timer::Prefetch)]);
}

#[test]
fn a_waiting_screenshot_starts_before_the_answer_is_handled() {
    // base's order (review-t10, Minor 1): the lock goes and a screenshot that waited behind a hover script starts,
    // reading the view as it was, before the answer is handled; so its height is the view's before the status row
    // comes (39 rows), or before a failed hover takes it away (38 rows)
    let height = |fx: &[Effect]| {
        fx.iter()
            .find_map(|e| match e {
                Effect::Eval(_, Reply::ShotLine { h_css, .. }) => Some(*h_css),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no screenshot started: {fx:?}"))
    };
    let (mut v, reply) = hovering();
    assert_eq!(v.screenshot(10.0), vec![]);
    let fx = v.replied(reply, Some("\"https://example.com/a\"".into()), 20.0);
    assert_eq!(height(&fx), v.vp.rows_to_css(39));
    assert!(v.status_shown());
    let (mut v, reply) = hovering();
    v.last.status = Some("https://example.com/a".into());
    assert_eq!(v.screenshot(10.0), vec![]);
    let fx = v.timer(Timer::Watchdog(reply), 5000.0);
    assert_eq!(height(&fx), v.vp.rows_to_css(38));
    assert!(!v.status_shown());
}

#[test]
fn an_answer_about_a_page_that_went_still_releases_the_lock() {
    let (mut v, reply) = hovering();
    peek::core::begin_page(&mut v.doc, &mut v.tiles);
    assert_eq!(v.replied(reply, Some("null".into()), 30.0), vec![Effect::PointerDone]);
    assert_eq!(v.gate.lock, Lock::Free);
}

#[test]
fn no_pointer_script_while_the_lock_is_held_or_the_page_loads() {
    let mut v = shown();
    assert_eq!(v.next_job(), vec![]);
    v.pointer.push(Job::Sel(SelOp::Text));
    assert!(v.gate.try_take(Lock::Capture(3)));
    assert_eq!(v.next_job(), vec![]);
    v.gate.release();
    v.doc.loaded = false;
    assert_eq!(v.next_job(), vec![]);
    v.doc.loaded = true;
    let fx = v.next_job();
    let reply = Reply::Sel { hold: v.gate.hold, marker: 1, op: SelOp::Text };
    assert_eq!(fx.first(), Some(&Effect::Eval(script::selection(SelOp::Text), reply)));
}

// Behaviour decision 11: WebKit sometimes holds a script's answer until the next script is sent. A held answer is
// nudged out with a no-op script every 100 ms; only 5 s of silence fails the step.

/// What a nudge sends: the no-op script, and the next nudge in 100 ms. The script is a string literal, as every page
/// script's answer is: the web view reads any other answer as none.
fn nudge(hold: u64) -> Vec<Effect> {
    assert_eq!(NUDGE_JS, "'0'");
    vec![Effect::Eval(NUDGE_JS.into(), Reply::Nudge), Effect::After(100, Timer::Nudge { hold })]
}

#[test]
fn a_held_reply_is_nudged_out_and_nothing_is_lost() {
    // the release after a drag: the selection's text, for the copy
    let (mut v, reply) = running(Job::Sel(SelOp::Text));
    let hold = v.gate.hold;
    // no answer after 100 ms: a no-op script goes after it, whose own answer is ignored
    assert_eq!(v.timer(Timer::Nudge { hold }, 100.0), nudge(hold));
    assert_eq!(v.replied(Reply::Nudge, Some("0".into()), 105.0), vec![]);
    assert_eq!(v.gate.lock, Lock::Pointer);
    // the held answer comes out: the step ends as it would have, and the text reaches the copy
    let text = Some("\"copied words\"".to_string());
    let fx = v.replied(reply.clone(), text, 110.0);
    assert_eq!(fx, vec![Effect::CopyText("copied words".into()), Effect::PointerDone]);
    assert_eq!(v.gate.lock, Lock::Free);
    // the nudges stop, and the watchdog does nothing
    assert_eq!(v.timer(Timer::Nudge { hold }, 200.0), vec![]);
    assert_eq!(v.timer(Timer::Watchdog(reply), 5000.0), vec![]);
}

#[test]
fn an_answer_that_never_comes_is_nudged_until_the_step_fails_at_5_s() {
    let (mut v, reply) = hovering();
    let hold = v.gate.hold;
    // a draw meanwhile found its tile missing and the lock held, and a relayout waits
    v.tiles.dirty = true;
    let req = RelayoutReq { zoom: None, resize: true };
    v.gate.request_relayout(req);
    for n in 1..50 {
        assert_eq!(v.timer(Timer::Nudge { hold }, n as f64 * 100.0), nudge(hold));
    }
    // 5 s of silence: the step fails, the lock goes, what waited starts (a hover's link is then unknown)
    let fx = v.timer(Timer::Watchdog(reply.clone()), 5000.0);
    let fallback = Fallback::Scale { top: 0, rows: 600 };
    let relayout = Relayout { hold: v.gate.hold, req, fallback, marker: 1, t0: 5000.0, anchor: None };
    assert_eq!(fx, [anchor_read(v.gate.hold, relayout), vec![Effect::PointerDone]].concat());
    assert_eq!(v.gate.lock, Lock::Relayout(req));
    // the owed draw stays owed while the relayout holds the lock
    assert_eq!(v.pointer_done(5000.0), vec![]);
    assert!(v.tiles.dirty);
    // the nudges stop; an answer after the failure changes nothing, the relayout keeps the lock
    assert_eq!(v.timer(Timer::Nudge { hold }, 5100.0), vec![]);
    let (lock, now_hold) = (v.gate.lock, v.gate.hold);
    assert_eq!(v.replied(reply.clone(), Some("\"https://example.com\"".into()), 6000.0), vec![]);
    assert_eq!((v.gate.lock, v.gate.hold), (lock, now_hold));
    // nor with the lock free again
    v.gate.release();
    assert_eq!(v.replied(reply, Some("null".into()), 7000.0), vec![]);
    assert_eq!(v.gate.lock, Lock::Free);
}

#[test]
fn a_failed_selection_step_keeps_the_selection_for_esc() {
    // a drag's extend fails: the page may hold a selection, so the viewer keeps "has a selection" and its rectangles
    let (mut v, reply) = running(Job::Sel(SelOp::Extend { x: 50.0, y: 60.0 }));
    assert!(!v.sel.has);
    let fx = v.timer(Timer::Watchdog(reply), 5000.0);
    assert_eq!(fx, vec![Effect::PointerDone]);
    assert!(v.sel.has);
    assert_eq!(v.gate.lock, Lock::Free);
    // Esc then clears it on the page
    let fx = v.on_key(Key::Esc, 5100.0, 5100.0);
    let reply = Reply::Sel { hold: v.gate.hold, marker: 1, op: SelOp::Clear };
    assert_eq!(fx.first(), Some(&Effect::Eval(script::selection(SelOp::Clear), reply)));
}

#[test]
fn a_late_answer_leaves_the_next_script_its_lock() {
    let (mut v, first) = hovering();
    v.timer(Timer::Watchdog(first.clone()), 5000.0);
    // the next script runs under a new hold
    v.pointer.push(Job::Sel(SelOp::Text));
    let fx = v.next_job();
    let Some(Effect::Eval(_, second)) = fx.first().cloned() else { panic!("{fx:?}") };
    assert_ne!(first, second);
    // the first script's answer comes now: the second keeps the lock, and its own answer still counts
    assert_eq!(v.replied(first, Some("null".into()), 5100.0), vec![]);
    assert_eq!(v.gate.lock, Lock::Pointer);
    let fx = v.replied(second, Some("\"text\"".into()), 5200.0);
    assert_eq!(fx, vec![Effect::CopyText("text".into()), Effect::PointerDone]);
    assert_eq!(v.gate.lock, Lock::Free);
}

#[test]
fn timers_for_an_answered_script_do_nothing() {
    let (mut v, first) = hovering();
    let first_hold = v.gate.hold;
    v.replied(first.clone(), Some("null".into()), 30.0);
    // the next script holds the lock when the first one's nudge and watchdog fire
    v.pointer.push(Job::Click { x: 1.0, y: 2.0 });
    v.next_job();
    assert_eq!(v.timer(Timer::Nudge { hold: first_hold }, 100.0), vec![]);
    assert_eq!(v.timer(Timer::Watchdog(first), 5000.0), vec![]);
    assert_eq!(v.gate.lock, Lock::Pointer);
}
