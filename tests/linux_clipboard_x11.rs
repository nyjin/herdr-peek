//! The desktop clipboard on a real X11 server (`linux::clipboard::SystemBackend`), with `xclip` as the other program:
//! text and a PNG copied by peek and read by `xclip`, and text put by `xclip` and read by peek. On the display in
//! `DISPLAY`, else on an `Xvfb` the test starts; skipped when there is neither, or no `xclip` (the Linux image of
//! `scripts/test-linux.sh` has `Xvfb` and `xclip`). Wayland is not covered here: no compositor runs in the image.
#![cfg(target_os = "linux")]

use peek::base::image::decode_png;
use peek::base::platform::{ClipboardWatcher, CopyHandler, Png};
use peek::linux::clipboard::{DesktopClipboard, SystemBackend};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// An `Xvfb` this test started, ended when dropped, with any `xclip` still serving the text it put (`xclip_in`): it
/// would otherwise outlive the test when an assertion fails before peek's next copy takes the clipboard from it.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = Command::new("pkill").args(["-f", "xclip -selection clipboard -i"]).status();
        let _ = self.0.kill();
        let _ = self.0.wait();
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
