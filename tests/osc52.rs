//! Copying text over SSH and at a console (`unix::osc52::Osc52Clipboard`): an OSC 52 sequence written to the pane's
//! terminal, which herdr passes on to the client's terminal (checked against herdr 0.9.5, Task 11's report).
use base64::Engine;
use peek::base::geom::Geometry;
use peek::base::platform::{CopyHandler, Tty};
use peek::unix::osc52::Osc52Clipboard;
use std::any::Any;
use std::sync::{Arc, Mutex};

/// A terminal that records what is written to it.
#[derive(Default)]
struct Recorder(Mutex<Vec<String>>);

impl Tty for Recorder {
    fn raw(&self) -> Box<dyn Any + Send> {
        Box::new(())
    }
    fn size(&self) -> Geometry {
        Geometry { cols: 80, rows: 24, cell_w: 10, cell_h: 20 }
    }
    fn pixel_size_known(&self) -> bool {
        true
    }
    fn resized(&self) -> bool {
        false
    }
    fn interrupted(&self) -> bool {
        false
    }
    fn read(&self, _: u64) -> Vec<u8> {
        Vec::new()
    }
    fn closed(&self) -> bool {
        false
    }
    fn write(&self, s: &str) {
        self.0.lock().unwrap().push(s.to_string());
    }
}

#[test]
fn a_copy_too_large_for_osc_52_fails_and_writes_nothing() {
    // Outer terminals drop a large OSC 52 silently: peek refuses above `MAX_BASE64` bytes of base64, so the toast
    // says the copy failed rather than "copied".
    use peek::unix::osc52::MAX_BASE64;
    let tty = Arc::new(Recorder::default());
    let clip = Osc52Clipboard::new(tty.clone());
    let fits = "a".repeat(MAX_BASE64 / 4 * 3);
    assert_eq!(base64::engine::general_purpose::STANDARD.encode(&fits).len(), MAX_BASE64);
    assert!(clip.copy(&fits).is_ok(), "exactly the bound fits");
    let over = "a".repeat(MAX_BASE64 / 4 * 3 + 1);
    assert_eq!(clip.copy(&over), Err("too large for OSC 52".to_string()));
    assert_eq!(tty.0.lock().unwrap().len(), 1, "the refused copy wrote nothing");
}

#[test]
fn osc52_writes_the_sequence() {
    let tty = Arc::new(Recorder::default());
    let clip = Osc52Clipboard::new(tty.clone());
    // Korean and a line break on purpose: the text goes as UTF-8 in base64, whole.
    let text = "선택한 글\nsecond line";
    clip.copy(text).unwrap();
    let b64 = base64::engine::general_purpose::STANDARD.encode(text);
    assert_eq!(*tty.0.lock().unwrap(), [format!("\x1b]52;c;{b64}\x07")], "one write: ESC ] 52 ; c ; <base64> BEL");
}
