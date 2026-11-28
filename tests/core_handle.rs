//! `core::Viewer::handle`, the one entry the driver calls: each event goes to the method for its kind, with the time
//! the driver handles it. The methods have tests of their own (`core_view`, `core_pointer`, `core_document`); these
//! check the routing and what `handle` adds: the start, the input's two times, and the log lines of a copy and a
//! Kitty reply.
mod common;

use common::Temp;
use peek::base::ansi;
use peek::base::geom::{Geometry, Viewport, TERMINAL_BUDGET};
use peek::base::input::{Input, Key, Mouse, MouseKind};
use peek::base::model::{Item, Mode, ViewState};
use peek::base::platform::{CopyError, LocalTime};
use peek::core::{Effect, Event, Measure, OpenAsk, Reading, Reply, Timer, Viewer};
use peek::services::script;
use serde_json::json;
use std::path::PathBuf;

const G: Geometry = Geometry { cols: 120, rows: 40, cell_w: 10, cell_h: 20 };

/// Nothing shown, with its session folder in `dir`.
fn viewer(dir: &Temp) -> Viewer {
    let vp = Viewport { g: G, dpr: 2.0, zoom: 150, doc_h: 0.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    Viewer::new(vp, dir.root.join("session"), 500.0, false)
}

/// `doc.md` in `dir` shown (page load 1), 4000 CSS px tall, with no tile captured.
fn shown(dir: &Temp) -> Viewer {
    let mut v = viewer(dir);
    let doc = dir.root.join("doc.md");
    v.vp.doc_h = 4000.0;
    v.doc.item = Some(Item { label: "doc.md".into(), path: Some(doc), line: None });
    peek::core::begin_page(&mut v.doc, &mut v.tiles);
    v.doc.loaded = true;
    v
}

/// The colour query `id` asked: the query written, the fonts read, its deadline in 300 ms.
fn asks(id: u64) -> Vec<Effect> {
    vec![Effect::Write(ansi::color_query()), Effect::ReadFonts(id), Effect::After(300, Timer::AskDeadline { id })]
}

#[test]
fn start_asks_the_terminal_and_measures_then_opens_the_file_or_waits() {
    let dir = Temp::new();
    // without a file: the colour query, the start's measure, then the waiting message
    let mut v = viewer(&dir);
    let waiting = Effect::Write("\x1b[3;3HWaiting for a click in the Claude pane ...".into());
    let fx = v.handle(Event::Start(None), 1.0);
    assert_eq!(fx, [asks(1), vec![Effect::Measure(Measure::Start), waiting]].concat());
    // with a file: its open instead, in the rendered view
    let mut v = viewer(&dir);
    let path = PathBuf::from("/x/doc.md");
    let fx = v.handle(Event::Start(Some(path.clone())), 1.0);
    let item = Item { label: "/x/doc.md".into(), path: Some(path), line: None };
    let open = OpenAsk { item, mode: Mode::Rendered, keep_top: None, token: 1, tries: 0 };
    assert_eq!(fx, [asks(1), vec![Effect::Measure(Measure::Start), Effect::Measure(Measure::Open(open))]].concat());
}

#[test]
fn input_goes_to_its_method_with_when_it_was_read_and_when_it_is_handled() {
    let dir = Temp::new();
    // a key and a wheel notch: as `on_key` and `on_mouse` with both times
    let (mut a, mut b) = (shown(&dir), shown(&dir));
    assert_eq!(a.handle(Event::Input(Input::Key(Key::Char('j')), 10.0), 15.0), b.on_key(Key::Char('j'), 10.0, 15.0));
    let wheel = Mouse { kind: MouseKind::WheelDown, button: 65, col: 60, row: 20 };
    assert_eq!(a.handle(Event::Input(Input::Mouse(wheel), 20.0), 25.0), b.on_mouse(wheel, 20.0, 25.0));
    assert_eq!(a.vp.view_top, 6);
    // `q` quits
    assert_eq!(a.handle(Event::Input(Input::Key(Key::Char('q')), 30.0), 30.0), vec![Effect::Quit]);
    // a Kitty reply is logged
    let fx = a.handle(Event::Input(Input::Reply("Gi=1;ENOMEM".into()), 31.0), 31.0);
    assert_eq!(fx, vec![Effect::Log(json!({"ev": "kitty-reply", "reply": "Gi=1;ENOMEM"}), None)]);
    // the colour query's answers: a colour and the attributes, as `on_osc` and `on_attributes`; with the fonts read
    // and not every colour answered, the theme is built at the deadline
    let (mut a, mut b) = (viewer(&dir), viewer(&dir));
    a.handle(Event::Start(None), 1.0);
    b.handle(Event::Start(None), 1.0);
    let osc = "11;rgb:ffff/ffff/ffff";
    assert_eq!(a.handle(Event::Input(Input::Osc(osc.into()), 2.0), 2.0), b.on_osc(osc));
    assert_eq!(a.handle(Event::Input(Input::Attributes, 3.0), 3.0), b.on_attributes());
    let fx = a.handle(Event::FontsRead { id: 1, fonts: vec!["Mono".into()], font_pt: None, ms: 9.0 }, 4.0);
    assert_eq!(fx, b.fonts_read(1, vec!["Mono".into()], None, 9.0));
    let fx = a.handle(Event::Timer(Timer::AskDeadline { id: 1 }), 301.0);
    let built = |e: &Effect| matches!(e, Effect::Log(line, None) if line["ev"] == "theme" && line["answered"] == 1);
    assert!(fx.iter().any(built), "{fx:?}");
}

#[test]
fn a_copy_is_logged_before_its_toast() {
    let dir = Temp::new();
    let mut v = shown(&dir);
    let fx = v.handle(Event::Copied { chars: 7, result: Ok(()) }, 5.0);
    assert_eq!(fx[0], Effect::Log(json!({"ev": "copy", "chars": 7, "ok": true}), None));
    assert_eq!(v.last.toast.as_ref().unwrap().text, "\u{25cf} Copied to clipboard");
    let fx = v.handle(Event::Copied { chars: 3, result: Err(CopyError::Failed("no pasteboard".into())) }, 6.0);
    assert_eq!(fx[0], Effect::Log(json!({"ev": "copy", "chars": 3, "ok": false}), None));
}

#[test]
fn copy_not_available_toasts_not_available() {
    let dir = Temp::new();
    let mut v = shown(&dir);
    let fx = v.handle(Event::Copied { chars: 4, result: Err(CopyError::NotAvailable) }, 5.0);
    assert_eq!(fx[0], Effect::Log(json!({"ev": "copy", "chars": 4, "ok": false}), None));
    assert_eq!(v.last.toast.as_ref().unwrap().text, "\u{2715} Copying is not available here");
}

#[test]
fn copy_failed_still_toasts_copy_failed() {
    let dir = Temp::new();
    let mut v = shown(&dir);
    v.handle(Event::Copied { chars: 4, result: Err(CopyError::Failed("x".into())) }, 5.0);
    assert_eq!(v.last.toast.as_ref().unwrap().text, "\u{2715} Copy failed: x");
}

#[test]
fn png_not_available_is_saved() {
    // no image copy here: the screenshot is still saved, and the toast says so without the clipboard
    let dir = Temp::new();
    let mut v = shown(&dir);
    let path = PathBuf::from("/shots/a.png");
    v.handle(Event::PngCopied { path: path.clone(), result: Err(CopyError::NotAvailable) }, 5.0);
    let toast = &v.last.toast.as_ref().unwrap().text;
    assert!(toast.starts_with("\u{25cf} Screenshot saved to ") && toast.ends_with("a.png"), "{toast}");
    v.handle(Event::PngCopied { path, result: Ok(()) }, 6.0);
    assert!(v.last.toast.as_ref().unwrap().text.ends_with(" \u{b7} copied to clipboard"));
}

#[test]
fn the_other_events_go_to_their_methods() {
    let dir = Temp::new();
    let (mut a, mut b) = (shown(&dir), shown(&dir));
    // the pane's new size, a new state from the source pane, the shown file's change, what a pointer script held up
    assert_eq!(a.handle(Event::Resized, 1.0), b.resized(1.0));
    let st = ViewState { seq: 1, items: vec![], mode: Mode::Rendered, command: None };
    let ev = Event::StateChanged { state: st.clone(), first: true };
    assert_eq!(a.handle(ev, 2.0), b.on_state(st, true, 2.0));
    let doc = dir.root.join("doc.md");
    assert_eq!(a.handle(Event::FileChanged(doc.clone()), 3.0), b.file_changed(&doc));
    assert_eq!(a.handle(Event::PointerDone, 4.0), b.pointer_done(4.0));
    // what comes back from the effects
    let (mut a, mut b) = (shown(&dir), shown(&dir));
    let ready = Reply::Ready { marker: 1 };
    let answer = Some("[true,4000,0]".to_string());
    assert_eq!(a.handle(Event::Evaluated(ready.clone(), answer.clone()), 5.0), b.replied(ready, answer, 5.0));
    assert_eq!(a.handle(Event::Timer(Timer::Prefetch), 6.0), b.timer(Timer::Prefetch, 6.0));
    let time = LocalTime { year: 2026, month: 11, day: 22, hour: 1, minute: 2, second: 3 };
    let reading = Reading { size: G, pixels_known: true, time };
    assert_eq!(
        a.handle(Event::Measured(Measure::Resize, reading), 7.0),
        b.measured(Measure::Resize, reading, 7.0)
    );
    assert_eq!(a.handle(Event::LoadStarted { marker: 1, result: Ok(()) }, 8.0), vec![Effect::Eval(
        script::ready(1),
        Reply::Ready { marker: 1 }
    )]);
}
