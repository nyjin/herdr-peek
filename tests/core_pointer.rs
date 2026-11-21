//! The pointer in core (`core::Viewer::on_mouse` and what it leads to): gestures, pointer scripts and their answers,
//! the selection, hover and links, as `src/mac/viewer.rs` did them at the base of Task 10. Mouse reports name cells;
//! the pane is 120 x 40 cells of 10 x 20 px at dpr 2 and page zoom 150 % (3 device px per CSS px). A `Call` effect is
//! a viewer function not in core yet.
use peek::base::ansi;
use peek::base::geom::{Geometry, Rect, Viewport};
use peek::base::input::{Key, Mouse, MouseKind};
use peek::base::model::{Item, Mode, SelOp};
use peek::core::lock::{Lock, RelayoutReq};
use peek::core::{Call, Effect, Reply, Timer, Viewer};
use peek::services::script;
use std::path::PathBuf;

const G: Geometry = Geometry { cols: 120, rows: 40, cell_w: 10, cell_h: 20 };

fn item_at(path: PathBuf) -> Item {
    Item { label: path.display().to_string(), path: Some(path), url: None, line: None }
}

/// `notes.md` shown (page load 1), 4000 CSS px tall, at its top; `base` is the session folder.
fn shown_in(base: PathBuf) -> Viewer {
    let vp = Viewport { g: G, dpr: 2.0, zoom: 150, doc_h: 4000.0, view_top: 0 };
    let mut v = Viewer::new(vp, base, 500.0, false);
    v.doc.item = Some(item_at(PathBuf::from("/tmp/peek-test-docs/notes.md")));
    v.doc.title = "notes.md".into();
    peek::core::begin_page(&mut v.doc, &mut v.tiles);
    v.doc.loaded = true;
    v
}

fn shown() -> Viewer {
    shown_in(PathBuf::from("/tmp/peek-test"))
}

fn call(c: Call) -> Effect {
    Effect::Call(c)
}

fn mouse(kind: MouseKind, button: u8, col: u32, row: u32) -> Mouse {
    Mouse { kind, button, col, row }
}

/// The document point (CSS px) a report at page cell `(col, row)` stands for, with the view at its top: the cell's
/// centre pixel, less row 1, at 3 device px per CSS px.
fn point(col: u32, row: u32) -> (f64, f64) {
    ((col as f64 - 0.5) * 10.0 / 3.0, ((row as f64 - 0.5) * 20.0 - 20.0) / 3.0)
}

/// Do what the viewer does with `Call::NextJob`: start the waiting pointer script. Its eval and its reply.
fn start(v: &mut Viewer) -> (String, Reply) {
    let fx = v.next_job();
    let Some(Effect::Eval(js, reply)) = fx.first().cloned() else { panic!("no script started: {fx:?}") };
    (js, reply)
}

#[test]
fn drag_extends_then_copies_on_release_with_a_toast() {
    let mut v = shown();
    // the press starts a selection where it lands
    assert_eq!(v.on_mouse(mouse(MouseKind::Press, 0, 10, 6), 0.0), vec![call(Call::NextJob)]);
    let (x, y) = point(10, 6);
    let (js, reply) = start(&mut v);
    assert_eq!(js, script::selection(SelOp::Press { x, y }));
    assert_eq!(reply, Reply::Sel { hold: v.gate.hold, marker: 1, op: SelOp::Press { x, y } });
    assert_eq!(v.replied(reply, Some("null".into()), 10.0), vec![call(Call::PointerDone)]);
    // the drag extends it; the page's rectangles come back in CSS px and are drawn in device px
    assert_eq!(v.on_mouse(mouse(MouseKind::Move, 0, 20, 6), 20.0), vec![call(Call::NextJob)]);
    let (x, y) = point(20, 6);
    let (js, reply) = start(&mut v);
    assert_eq!(js, script::selection(SelOp::Extend { x, y }));
    let fx = v.replied(reply, Some("[[10,20,100,18]]".into()), 30.0);
    assert_eq!(fx, vec![call(Call::Draw(30.0)), call(Call::PointerDone)]);
    assert_eq!(v.sel.rects, vec![Rect { x: 30.0, y: 60.0, w: 300.0, h: 54.0 }]);
    assert!(v.sel.has);
    // the release asks for the text; the tiles around the view are fetched again now the button is up
    let fx = v.on_mouse(mouse(MouseKind::Release, 0, 20, 6), 40.0);
    assert_eq!(fx, vec![call(Call::NextJob), call(Call::PrefetchIn(40))]);
    let (js, reply) = start(&mut v);
    assert_eq!(js, script::selection(SelOp::Text));
    let fx = v.replied(reply, Some("\"two words\"".into()), 50.0);
    assert_eq!(fx, vec![Effect::CopyText("two words".into()), call(Call::PointerDone)]);
    // the copy's result: a toast for 2 s, or why it failed
    let fx = v.copied(Ok(()), 60.0);
    assert_eq!(fx[0], call(Call::Draw(60.0)));
    assert!(matches!(fx[1], Effect::After(2000, Timer::Toast { .. })));
    assert_eq!(v.last.toast.as_ref().map(|t| t.text.as_str()), Some("\u{25cf} Copied to clipboard"));
    v.copied(Err("the clipboard refused the text".into()), 70.0);
    let failed = "\u{2715} Copy failed: the clipboard refused the text";
    assert_eq!(v.last.toast.as_ref().map(|t| t.text.as_str()), Some(failed));
    // an empty selection copies nothing
    v.on_mouse(mouse(MouseKind::Press, 0, 30, 9), 3000.0);
    let (_, reply) = start(&mut v);
    v.replied(reply, Some("null".into()), 3010.0);
    v.on_mouse(mouse(MouseKind::Move, 0, 31, 9), 3020.0);
    let (_, reply) = start(&mut v);
    v.replied(reply, Some("[]".into()), 3030.0);
    v.on_mouse(mouse(MouseKind::Release, 0, 31, 9), 3040.0);
    let (_, reply) = start(&mut v);
    assert_eq!(v.replied(reply, Some("\"\"".into()), 3050.0), vec![call(Call::PointerDone)]);
}

#[test]
fn double_click_selects_a_word() {
    let mut v = shown();
    let (x, y) = point(12, 8);
    // a first click: press and release in one cell follow the link under it, if any
    v.on_mouse(mouse(MouseKind::Press, 0, 12, 8), 0.0);
    let (_, reply) = start(&mut v);
    v.replied(reply, Some("null".into()), 5.0);
    v.on_mouse(mouse(MouseKind::Release, 0, 12, 8), 50.0);
    let (js, reply) = start(&mut v);
    assert_eq!(js, script::hit(x, y));
    assert_eq!(v.replied(reply, Some("null".into()), 60.0), vec![call(Call::PointerDone)]);
    // a second press in the same cell within the system's interval selects the word
    assert_eq!(v.on_mouse(mouse(MouseKind::Press, 0, 12, 8), 200.0), vec![call(Call::NextJob)]);
    let (js, reply) = start(&mut v);
    assert_eq!(js, script::selection(SelOp::Word { x, y }));
    let fx = v.replied(reply, Some("[[40,60,30,18]]".into()), 210.0);
    assert_eq!(fx, vec![call(Call::Draw(210.0)), call(Call::PointerDone)]);
    assert!(v.sel.has);
    // its release copies it
    v.on_mouse(mouse(MouseKind::Release, 0, 12, 8), 260.0);
    let (js, _) = start(&mut v);
    assert_eq!(js, script::selection(SelOp::Text));
}

#[test]
fn hover_shows_the_status_row_unless_held_or_toasted() {
    let mut v = shown();
    // a resting pointer asks for the link under it
    assert_eq!(v.on_mouse(mouse(MouseKind::Move, 3, 5, 3), 0.0), vec![call(Call::NextJob)]);
    let (x, y) = point(5, 3);
    let (js, reply) = start(&mut v);
    assert_eq!(js, script::hit(x, y));
    assert_eq!(reply, Reply::Hit { hold: v.gate.hold, marker: 1, click: false });
    let fx = v.replied(reply, Some("\"https://example.com/a\"".into()), 10.0);
    assert_eq!(fx, vec![call(Call::Draw(10.0)), call(Call::PointerDone)]);
    assert!(v.status_shown());
    assert_eq!(v.view_rows(), 38);
    // the same link again changes nothing
    v.on_mouse(mouse(MouseKind::Move, 3, 6, 3), 20.0);
    let (_, reply) = start(&mut v);
    assert_eq!(v.replied(reply, Some("\"https://example.com/a\"".into()), 30.0), vec![call(Call::PointerDone)]);
    // a press hides it (the page takes its row back, cleared first); the release brings it back
    let fx = v.on_mouse(mouse(MouseKind::Press, 0, 40, 10), 40.0);
    let clear = Effect::Write(format!("{}{}", ansi::clear_row(40), ansi::caret(None)));
    assert_eq!(fx[..2], [clear, call(Call::Draw(40.0))]);
    assert!(!v.status_shown());
    let (_, reply) = start(&mut v);
    v.replied(reply, Some("null".into()), 45.0);
    let fx = v.on_mouse(mouse(MouseKind::Release, 0, 40, 10), 50.0);
    assert_eq!(fx[0], call(Call::Draw(50.0)));
    assert!(v.status_shown());
    // a toast takes the last row from it
    v.toast("\u{25cf} Screenshot saved".into(), 60.0);
    assert!(!v.status_shown());
    // the bar's tooltips take over from it, and a waiting hover is dropped
    v.last.toast = None;
    let (_, reply) = start(&mut v);
    v.replied(reply, Some("null".into()), 65.0);
    v.last.status = Some("https://example.com/a".into());
    v.pointer.push(peek::core::pointer::Job::Hover { x: 1.0, y: 1.0 });
    v.on_mouse(mouse(MouseKind::Move, 3, 70, 1), 70.0);
    assert_eq!(v.last.status, None);
    assert!(v.pointer.jobs.is_empty());
}

#[test]
fn click_on_a_link_opens_or_pushes_history_and_back_returns() {
    let dir = std::env::temp_dir().join(format!("peek-core-pointer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let other = dir.join("other.md");
    std::fs::write(&other, "# Other\n").unwrap();
    let click = |v: &mut Viewer, answer: &str| {
        v.on_mouse(mouse(MouseKind::Press, 0, 5, 3), 0.0);
        let (_, reply) = start(v);
        v.replied(reply, Some("null".into()), 1.0);
        v.on_mouse(mouse(MouseKind::Release, 0, 5, 3), 2.0);
        let (_, reply) = start(v);
        assert!(matches!(reply, Reply::Hit { click: true, .. }));
        v.replied(reply, Some(answer.into()), 3.0)
    };
    // a web address and a mail link go to the opener
    let mut v = shown();
    let fx = click(&mut v, "\"https://example.com/b\"");
    assert_eq!(fx, vec![Effect::Open("https://example.com/b".into()), call(Call::PointerDone)]);
    let mut v = shown();
    let fx = click(&mut v, "\"mailto:someone@example.com\"");
    assert_eq!(fx[0], Effect::Open("mailto:someone@example.com".into()));
    // an anchor scrolls to it
    let mut v = shown();
    let fx = click(&mut v, "\"#part-2\"");
    assert_eq!(fx[0], Effect::Eval(script::element_top("part-2"), Reply::Anchor { marker: 1 }));
    let fx = v.replied(Reply::Anchor { marker: 1 }, Some("300".into()), 10.0);
    assert_eq!(fx, vec![call(Call::Draw(10.0))]);
    assert_eq!(v.vp.view_top, v.vp.row_at(300.0));
    // a local file opens here, the place left pushed on the history (the bar gains Back, drawn at once)
    let mut v = shown();
    v.vp.view_top = 12;
    let fx = click(&mut v, &format!("\"file://{}\"", other.display()));
    let open = call(Call::Open { item: item_at(other.clone()), mode: Mode::Rendered, keep_top: None });
    assert!(matches!(fx.as_slice(), [Effect::Write(_), o, p] if *o == open && *p == call(Call::PointerDone)), "{fx:?}");
    assert!(!v.history.is_empty());
    // Back returns to it
    let fx = v.on_key(Key::Char('h'), 20.0);
    let notes = item_at(PathBuf::from("/tmp/peek-test-docs/notes.md"));
    let back = call(Call::Open { item: notes, mode: Mode::Rendered, keep_top: Some(12) });
    assert!(matches!(fx.as_slice(), [Effect::Write(_), b] if *b == back), "{fx:?}");
    assert!(v.history.is_empty());
    // a link to an anchor in the shown document scrolls; a link to a missing file does nothing
    let mut v = shown();
    let fx = click(&mut v, "\"file:///tmp/peek-test-docs/notes.md#part%203\"");
    assert_eq!(fx[0], Effect::Eval(script::element_top("part 3"), Reply::Anchor { marker: 1 }));
    let mut v = shown();
    assert_eq!(click(&mut v, "\"file:///tmp/peek-test-docs/missing.md\""), vec![call(Call::PointerDone)]);
    // the status row stands for its link: a press on it follows that link
    let mut v = shown();
    v.last.status = Some("https://example.com/c".into());
    assert_eq!(v.on_mouse(mouse(MouseKind::Press, 0, 3, 40), 30.0), vec![Effect::Open("https://example.com/c".into())]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn pointer_job_waits_while_a_capture_holds_the_lock() {
    let mut v = shown();
    assert!(v.gate.try_take(Lock::Capture(0)));
    assert_eq!(v.on_mouse(mouse(MouseKind::Move, 3, 5, 3), 0.0), vec![call(Call::NextJob)]);
    assert_eq!(v.next_job(), vec![]);
    assert_eq!(v.pointer.jobs.len(), 1);
    // a newer hover replaces the one waiting
    v.on_mouse(mouse(MouseKind::Move, 3, 9, 3), 10.0);
    assert_eq!(v.pointer.jobs.len(), 1);
    // the capture lets go: the script runs, for the newer point
    v.gate.release();
    let (x, y) = point(9, 3);
    let (js, _) = start(&mut v);
    assert_eq!(js, script::hit(x, y));
    // nothing is queued while a page loads or the choice list stands over it
    let mut v = shown();
    v.doc.loaded = false;
    v.on_mouse(mouse(MouseKind::Move, 3, 5, 3), 0.0);
    assert!(v.pointer.jobs.is_empty());
    v.doc.loaded = true;
    v.choices.items = vec![item_at(PathBuf::from("/tmp/a.md")), item_at(PathBuf::from("/tmp/b.md"))];
    v.on_mouse(mouse(MouseKind::Move, 3, 7, 3), 10.0);
    assert!(v.pointer.jobs.is_empty());
}

#[test]
fn stale_pointer_reply_is_dropped() {
    let mut v = shown();
    v.on_mouse(mouse(MouseKind::Move, 3, 5, 3), 0.0);
    let (_, reply) = start(&mut v);
    // another page loads before the answer: the lock still goes, the answer is not shown
    peek::core::begin_page(&mut v.doc, &mut v.tiles);
    let fx = v.replied(reply, Some("\"https://example.com/a\"".into()), 10.0);
    assert_eq!(fx, vec![call(Call::PointerDone)]);
    assert_eq!(v.last.status, None);
    assert_eq!(v.gate.lock, Lock::Free);
    // so is an anchor's answer about the page that went
    v.vp.view_top = 4;
    assert_eq!(v.replied(Reply::Anchor { marker: 1 }, Some("300".into()), 20.0), vec![]);
    assert_eq!(v.vp.view_top, 4);
}

#[test]
fn selection_rects_follow_a_relayout() {
    let mut v = shown();
    v.vp.zoom = 100;
    v.sel.set_rects(vec![Rect { x: 20.0, y: 40.0, w: 200.0, h: 36.0 }]);
    // a relayout to 150 %: the rectangles go (never drawn at their old place) and are asked for again, while the
    // selection stays, so Esc still clears it
    let req = RelayoutReq { zoom: Some(150), resize: false };
    req.apply_zoom(&mut v.vp);
    assert_eq!(v.refresh_selection(), vec![call(Call::NextJob)]);
    assert!(v.sel.rects.is_empty() && v.sel.has);
    assert_eq!(v.sel.clear_job(), Some(peek::core::pointer::Job::Sel(SelOp::Clear)));
    let (js, reply) = start(&mut v);
    assert_eq!(js, script::selection(SelOp::Rects));
    // the same CSS rectangles now cover 3 device px per CSS px
    let fx = v.replied(reply, Some("[[10,20,100,18]]".into()), 10.0);
    assert_eq!(fx, vec![call(Call::Draw(10.0)), call(Call::PointerDone)]);
    assert_eq!(v.sel.rects, vec![Rect { x: 30.0, y: 60.0, w: 300.0, h: 54.0 }]);
    // without a selection nothing is asked
    let mut v = shown();
    assert_eq!(v.refresh_selection(), vec![]);
}

#[test]
fn wheel_bar_and_toast_clicks() {
    let mut v = shown();
    assert_eq!(v.on_mouse(mouse(MouseKind::WheelDown, 0, 50, 10), 5.0), vec![call(Call::Scroll(3, 5.0))]);
    assert_eq!(v.on_mouse(mouse(MouseKind::WheelUp, 0, 50, 10), 6.0), vec![call(Call::Scroll(-3, 6.0))]);
    // a click on the toast ends it
    v.toast("\u{25cf} Copied to clipboard".into(), 0.0);
    let fx = v.on_mouse(mouse(MouseKind::Press, 0, 10, 40), 7.0);
    assert_eq!(fx, vec![Effect::Write(ansi::clear_row(40)), call(Call::Draw(7.0))]);
    assert!(v.last.toast.is_none());
    // row 1: hovering an item draws the row; a press runs the item (the bar's Find at columns 78-86)
    v.draw_bar();
    let fx = v.on_mouse(mouse(MouseKind::Move, 3, 80, 1), 8.0);
    assert!(matches!(fx.first(), Some(Effect::Write(_))), "{fx:?}");
    assert_eq!(v.row1.hover, Some(1));
    v.on_mouse(mouse(MouseKind::Press, 0, 80, 1), 9.0);
    assert!(v.row1.find().is_some());
}

#[test]
fn browser_opens_the_page_copy_or_the_address() {
    let base = std::env::temp_dir().join(format!("peek-core-browser-{}", std::process::id()));
    std::fs::create_dir_all(base.join("browser")).unwrap();
    let doc = base.join("doc.md");
    std::fs::write(&doc, "# Title\n\ntext\n").unwrap();
    let mut v = shown_in(base.clone());
    v.doc.item = Some(item_at(doc.clone()));
    let copy = base.join("browser").join("doc.md.html");
    assert_eq!(v.browser(), vec![Effect::Open(copy.display().to_string())]);
    assert!(std::fs::read_to_string(&copy).unwrap().contains("Title"));
    // a link opens its own address
    let pr = "https://github.com/o/r/pull/1".to_string();
    v.doc.item = Some(Item { label: "PR".into(), path: None, url: Some(pr), line: None });
    assert_eq!(v.browser(), vec![Effect::Open("https://github.com/o/r/pull/1".into())]);
    // a copy that cannot be written says why, through herdr
    v.doc.item = Some(item_at(doc.clone()));
    std::fs::remove_dir_all(base.join("browser")).unwrap();
    let fx = v.browser();
    assert!(matches!(fx.as_slice(), [Effect::Notify(m)] if m.starts_with("Cannot open in the browser: ")), "{fx:?}");
    std::fs::remove_dir_all(&base).unwrap();
}
