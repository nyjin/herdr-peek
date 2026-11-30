//! The desktop clipboard on a real X11 server: the viewer's copies (`linux::clipboard::SystemBackend`) with `xclip` as
//! the other program, and the select-to-open watcher's view (`linux::x11_watch`), against `xclip` and a selection
//! owner this test plays itself (it offers the targets a case needs and records what it is asked). On the display in
//! `DISPLAY`, else on an `Xvfb` each test starts; skipped when there is neither, or no `xclip` (the Linux image of
//! `scripts/test-linux.sh` has `Xvfb` and `xclip`). The tests take turns: a display has one clipboard.
#![cfg(target_os = "linux")]

use peek::base::image::decode_png;
use peek::base::platform::{ClipboardWatcher, CopyHandler, Png};
use peek::cli::watch::{selected_text, Poll};
use peek::linux::clip_watch::MARKER;
use peek::linux::clipboard::{DesktopClipboard, SystemBackend};
use peek::linux::x11_watch::x11_watcher;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, SelectionNotifyEvent, WindowClass,
    SELECTION_NOTIFY_EVENT,
};
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

/// One test at a time: a display has one clipboard, and `display` sets `DISPLAY` for the process.
static TURN: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// An `Xvfb` this test started, ended when dropped, with any `xclip` still serving the text it put (`xclip_in`): it
/// would otherwise outlive the test when an assertion fails before peek's next copy takes the clipboard from it.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = Command::new("pkill").args(["-f", "xclip -selection clipboard -i"]).status();
        let _ = self.0.kill();
        let _ = self.0.wait();
        // the next test starts its own
        std::env::remove_var("DISPLAY");
    }
}

/// A display to use: `DISPLAY` as it is, or an `Xvfb` started here, `DISPLAY` set to it. `None` when neither exists.
fn display() -> Option<Option<Server>> {
    if std::env::var_os("DISPLAY").is_some() {
        return Some(None);
    }
    // `-displayfd 1`: Xvfb picks a free display and writes its number once it accepts connections.
    let mut child = Command::new("Xvfb")
        .args(["-displayfd", "1", "-nolisten", "tcp"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut line = String::new();
    BufReader::new(child.stdout.take()?).read_line(&mut line).ok()?;
    let server = Server(child);
    let number: u32 = line.trim().parse().ok()?;
    std::env::set_var("DISPLAY", format!(":{number}"));
    Some(Some(server))
}

/// `xclip` reading the clipboard as `target`.
fn xclip_out(target: &str) -> Vec<u8> {
    let out = Command::new("xclip").args(["-selection", "clipboard", "-t", target, "-o"]).output().unwrap();
    assert!(out.status.success(), "xclip -o {target}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

/// `xclip` putting `file`'s text on the clipboard. It stays in the background to serve it, so its output goes nowhere:
/// a pipe it held open would never end. Its first process exits before the server has seen it take the clipboard
/// (the request is still in its buffer), so a reader waits for the text (`until`).
fn xclip_in(file: &std::path::Path) {
    let status = Command::new("xclip")
        .args(["-selection", "clipboard", "-i"])
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

/// Whether `ok` holds within 5 s, asked every 10 ms: a bound for a slow machine, not a measure.
fn until(ok: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    ok()
}

/// A 3×2 RGB PNG.
fn sample_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, 3, 2);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().unwrap();
    writer.write_image_data(&[255, 0, 0, 0, 255, 0, 0, 0, 255, 10, 20, 30, 40, 50, 60, 70, 80, 90]).unwrap();
    writer.finish().unwrap();
    out
}

#[test]
fn x11_round_trip_text_and_png() {
    let _turn = turn();
    if Command::new("xclip").arg("-version").stderr(Stdio::null()).output().is_err() {
        eprintln!("x11_round_trip_text_and_png: skipped, no xclip");
        return;
    }
    let Some(_server) = display() else {
        eprintln!("x11_round_trip_text_and_png: skipped, no DISPLAY and no Xvfb");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let backend = SystemBackend::new().expect("the X11 clipboard");
    let clip = DesktopClipboard::new(Box::new(backend), dir.path().join("copy-mark"));

    // peek's text, read by another program; non-ASCII so the UTF-8 target is the one served.
    let text = "peek: x11 round trip \u{2713}";
    // Each look starts with `change_id`, as the watcher's tick does: `text` and `is_peek_copy` answer from its read.
    CopyHandler::<str>::copy(&clip, text).unwrap();
    assert_eq!(String::from_utf8(xclip_out("UTF8_STRING")).unwrap(), text);
    let after_copy = clip.change_id().unwrap();
    assert!(clip.is_peek_copy());

    // Another program's text, read by peek.
    let theirs = dir.path().join("theirs.txt");
    std::fs::write(&theirs, "src/main.rs").unwrap();
    xclip_in(&theirs);
    let read = || {
        clip.change_id().unwrap();
        clip.text().as_deref() == Some("src/main.rs")
    };
    assert!(until(read), "xclip's text: {:?}", clip.text());
    assert!(clip.change_id().unwrap() > after_copy);
    assert!(!clip.is_peek_copy());

    // peek's image, read back as a PNG with the same pixels.
    let png = sample_png();
    let file = dir.path().join("shot.png");
    std::fs::write(&file, &png).unwrap();
    CopyHandler::<Png>::copy(&clip, &Png(file)).unwrap();
    let served = xclip_out("image/png");
    assert_eq!(decode_png(&served).unwrap(), decode_png(&png).unwrap());
}

/// A program that owns the clipboard: it offers `targets` (`TARGETS` itself is always answered), serves `text` as
/// `UTF8_STRING` when it offers that, refuses the rest, and records every target it is asked for. A silent one
/// records the requests and never answers. It serves until the display ends.
struct Owner {
    asked: Arc<Mutex<Vec<String>>>,
}

impl Owner {
    fn take(targets: &[&str], text: &str, silent: bool) -> Owner {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (ready_tx, ready) = std::sync::mpsc::channel();
        let targets: Vec<String> = targets.iter().map(|t| t.to_string()).collect();
        let text = text.to_string();
        let log = asked.clone();
        std::thread::spawn(move || {
            let (conn, screen) = x11rb::connect(None).unwrap();
            let root = conn.setup().roots[screen].root;
            let win = conn.generate_id().unwrap();
            let aux = CreateWindowAux::new();
            conn.create_window(0, win, root, 0, 0, 1, 1, 0, WindowClass::INPUT_OUTPUT, 0, &aux).unwrap();
            let atom = |name: &str| conn.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom;
            let clipboard = atom("CLIPBOARD");
            let offered: Vec<u32> = std::iter::once("TARGETS".to_string())
                .chain(targets.iter().cloned())
                .map(|t| atom(&t))
                .collect();
            let (targets_atom, utf8) = (atom("TARGETS"), atom("UTF8_STRING"));
            conn.set_selection_owner(win, clipboard, x11rb::CURRENT_TIME).unwrap();
            conn.get_selection_owner(clipboard).unwrap().reply().unwrap();
            ready_tx.send(()).unwrap();
            while let Ok(event) = conn.wait_for_event() {
                let Event::SelectionRequest(req) = event else { continue };
                let name = conn.get_atom_name(req.target).unwrap().reply().unwrap().name;
                log.lock().unwrap().push(String::from_utf8_lossy(&name).into_owned());
                if silent {
                    continue;
                }
                let property = if req.target == targets_atom {
                    conn.change_property32(PropMode::REPLACE, req.requestor, req.property, AtomEnum::ATOM, &offered)
                        .unwrap();
                    req.property
                } else if req.target == utf8 && offered.contains(&utf8) {
                    conn.change_property8(PropMode::REPLACE, req.requestor, req.property, utf8, text.as_bytes())
                        .unwrap();
                    req.property
                } else {
                    x11rb::NONE
                };
                let notify = SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT,
                    sequence: 0,
                    time: req.time,
                    requestor: req.requestor,
                    selection: req.selection,
                    target: req.target,
                    property,
                };
                conn.send_event(false, req.requestor, EventMask::NO_EVENT, notify).unwrap();
                conn.flush().unwrap();
            }
        });
        ready.recv().unwrap();
        Owner { asked }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

/// The watcher and a poll that has seen the clipboard as it is; `None` (the test skips) without a display.
fn watcher_on_display(name: &str) -> Option<(Server, tempfile::TempDir)> {
    if std::env::var_os("DISPLAY").is_some() {
        eprintln!("{name}: skipped, it needs a display of its own (DISPLAY is set)");
        return None;
    }
    match display() {
        Some(Some(server)) => Some((server, tempfile::tempdir().unwrap())),
        _ => {
            eprintln!("{name}: skipped, no Xvfb");
            None
        }
    }
}

/// Waits until the watcher has counted a copy after `before`.
fn counted(clip: &dyn ClipboardWatcher, before: u64) {
    assert!(until(|| clip.change_id().unwrap() != before), "the watcher saw no new owner");
}

#[test]
fn a_marked_copy_is_skipped_unread() {
    let _turn = turn();
    let Some((_server, dir)) = watcher_on_display("a_marked_copy_is_skipped_unread") else { return };
    let clip = x11_watcher(dir.path().join("copy-mark")).unwrap();
    let mut poll = Poll::new(&clip).unwrap();
    let before = clip.change_id().unwrap();
    let owner = Owner::take(&["UTF8_STRING", MARKER], "not-a-real-secret", false);
    counted(&clip, before);
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    let asked = owner.asked();
    assert!(asked.iter().any(|t| t == "TARGETS"), "{asked:?}");
    assert!(!asked.iter().any(|t| t == "UTF8_STRING"), "the text was asked for: {asked:?}");
}

#[test]
fn an_unmarked_copy_is_read() {
    let _turn = turn();
    if Command::new("xclip").arg("-version").stderr(Stdio::null()).output().is_err() {
        eprintln!("an_unmarked_copy_is_read: skipped, no xclip");
        return;
    }
    let Some((_server, dir)) = watcher_on_display("an_unmarked_copy_is_read") else { return };
    let clip = x11_watcher(dir.path().join("copy-mark")).unwrap();
    let mut poll = Poll::new(&clip).unwrap();
    let before = clip.change_id().unwrap();
    let theirs = dir.path().join("theirs.txt");
    std::fs::write(&theirs, "src/main.rs").unwrap();
    xclip_in(&theirs);
    counted(&clip, before);
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("src/main.rs".to_string())));
}

#[test]
fn nothing_is_asked_while_off() {
    let _turn = turn();
    let Some((_server, dir)) = watcher_on_display("nothing_is_asked_while_off") else { return };
    let clip = x11_watcher(dir.path().join("copy-mark")).unwrap();
    let mut poll = Poll::paused();
    let before = clip.change_id().unwrap();
    let owner = Owner::take(&["UTF8_STRING"], "docs/a.md", false);
    counted(&clip, before);
    assert_eq!(selected_text(&mut poll, &clip, false), Ok(None));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(owner.asked(), Vec::<String>::new());
}

#[test]
fn silent_owner_times_out() {
    let _turn = turn();
    let Some((_server, dir)) = watcher_on_display("silent_owner_times_out") else { return };
    let clip = x11_watcher(dir.path().join("copy-mark")).unwrap();
    let mut poll = Poll::new(&clip).unwrap();
    let before = clip.change_id().unwrap();
    let owner = Owner::take(&["UTF8_STRING"], "docs/a.md", true);
    counted(&clip, before);
    let start = Instant::now();
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    assert!(start.elapsed() < Duration::from_millis(1500), "took {:?}", start.elapsed());
    assert!(owner.asked().iter().any(|t| t == "TARGETS"));
}

#[test]
fn non_text_copy_gives_no_text() {
    let _turn = turn();
    let Some((_server, dir)) = watcher_on_display("non_text_copy_gives_no_text") else { return };
    let clip = x11_watcher(dir.path().join("copy-mark")).unwrap();
    let mut poll = Poll::new(&clip).unwrap();
    let before = clip.change_id().unwrap();
    let _owner = Owner::take(&["image/png"], "", false);
    counted(&clip, before);
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
}
