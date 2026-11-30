//! The desktop clipboard's copy side (`linux::clipboard::DesktopClipboard`) over a fake backend: peek's copies marked
//! in the mark file, which holds a hash and never the text, and the backend released before the viewer exits. The
//! watcher's side is `linux::clip_watch` (`tests/linux_clip_watch.rs`).
use peek::base::platform::{CopyHandler, Png};
use peek::linux::clipboard::{ClipBackend, DesktopClipboard};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What a fake clipboard holds: text, or a PNG's bytes. Several backends sharing one stand for several processes
/// seeing one system clipboard.
#[derive(Clone, Debug, Default, PartialEq)]
enum Held {
    #[default]
    Empty,
    Text(String),
    Png(Vec<u8>),
}

/// The shared clipboard.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Held>>);

impl Fake {
    fn put(&self, held: Held) {
        *self.0.lock().unwrap() = held;
    }

    fn held(&self) -> Held {
        self.0.lock().unwrap().clone()
    }
}

impl ClipBackend for Fake {
    fn set_text(&self, t: &str) -> Result<(), String> {
        self.put(Held::Text(t.to_string()));
        Ok(())
    }

    fn set_png(&self, png: &[u8]) -> Result<(), String> {
        self.put(Held::Png(png.to_vec()));
        Ok(())
    }
}

fn clipboard(fake: &Fake, mark: &Path) -> DesktopClipboard {
    DesktopClipboard::new(Box::new(fake.clone()), mark.to_path_buf())
}

fn mark_in(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("state").join("copy-mark")
}

#[test]
fn mark_file_holds_no_text() {
    let dir = tempfile::tempdir().unwrap();
    let mark = mark_in(&dir);
    let fake = Fake::default();
    let clip = clipboard(&fake, &mark);

    let secret = "the password is hunter2";
    CopyHandler::<str>::copy(&clip, secret).unwrap();
    let written = std::fs::read_to_string(&mark).unwrap();
    assert!(!written.contains("hunter2"), "the mark holds the text: {written:?}");
    let hex = written.trim();
    assert_eq!(hex.len(), 64, "a SHA-256 in hex: {written:?}");
    assert!(hex.bytes().all(|b| b.is_ascii_hexdigit()), "a SHA-256 in hex: {written:?}");
}

#[test]
fn a_mark_that_cannot_be_written_fails_the_copy_and_leaves_the_clipboard() {
    let dir = tempfile::tempdir().unwrap();
    // The mark's folder is a file, so the mark cannot be written.
    let blocker = dir.path().join("state");
    std::fs::write(&blocker, "").unwrap();
    let fake = Fake::default();
    fake.put(Held::Text("before".into()));
    let clip = clipboard(&fake, &blocker.join("copy-mark"));

    assert!(CopyHandler::<str>::copy(&clip, "after").is_err());
    assert_eq!(fake.held(), Held::Text("before".into()), "an unmarked copy would be opened by the watcher");
}

#[test]
fn png_copy_puts_the_file_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("shot.png");
    std::fs::write(&file, [0x89, b'P', b'N', b'G']).unwrap();
    let fake = Fake::default();
    let clip = clipboard(&fake, &mark_in(&dir));

    CopyHandler::<Png>::copy(&clip, &Png(file)).unwrap();
    assert_eq!(fake.held(), Held::Png(vec![0x89, b'P', b'N', b'G']));
    let missing = CopyHandler::<Png>::copy(&clip, &Png(dir.path().join("gone.png")));
    assert!(missing.is_err(), "a file that cannot be read");
}

/// A backend that says when it was dropped.
struct Dropped(Fake, Arc<Mutex<bool>>);

impl ClipBackend for Dropped {
    fn set_text(&self, t: &str) -> Result<(), String> {
        self.0.set_text(t)
    }
    fn set_png(&self, png: &[u8]) -> Result<(), String> {
        self.0.set_png(png)
    }
}

impl Drop for Dropped {
    fn drop(&mut self) {
        *self.1.lock().unwrap() = true;
    }
}

#[test]
fn release_drops_the_backend_before_the_viewer_exits() {
    // On X11 and Wayland the copy lives while its owner does: dropping the backend lets a clipboard manager take it.
    let dir = tempfile::tempdir().unwrap();
    let dropped = Arc::new(Mutex::new(false));
    let clip = DesktopClipboard::new(Box::new(Dropped(Fake::default(), dropped.clone())), mark_in(&dir));
    CopyHandler::<str>::copy(&clip, "kept by the manager").unwrap();
    clip.release();
    assert!(*dropped.lock().unwrap(), "the backend is dropped");
    assert!(CopyHandler::<str>::copy(&clip, "after").is_err(), "a copy after the release fails, and says so");
}
