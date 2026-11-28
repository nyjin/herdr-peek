//! The desktop clipboard's logic (`linux::clipboard::DesktopClipboard`) over a fake backend: the change id derived
//! from the text, and peek's own copies recognised across two instances (the viewer copies, the watcher watches)
//! through the mark file, which holds a hash and never the text.
use peek::base::platform::{ClipboardWatcher, CopyHandler, Png};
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

/// The shared clipboard, and how many times its text was read.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Held>>, Arc<Mutex<usize>>);

impl Fake {
    fn put(&self, held: Held) {
        *self.0.lock().unwrap() = held;
    }

    fn held(&self) -> Held {
        self.0.lock().unwrap().clone()
    }

    fn reads(&self) -> usize {
        *self.1.lock().unwrap()
    }
}

impl ClipBackend for Fake {
    fn get_text(&self) -> Option<String> {
        *self.1.lock().unwrap() += 1;
        match &*self.0.lock().unwrap() {
            Held::Text(t) => Some(t.clone()),
            _ => None,
        }
    }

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
fn change_id_grows_only_on_a_different_text() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let clip = clipboard(&fake, &mark_in(&dir));

    let start = clip.change_id().unwrap();
    assert_eq!(clip.change_id().unwrap(), start, "nothing written, nothing changed");

    fake.put(Held::Text("a.md".into()));
    let first = clip.change_id().unwrap();
    assert!(first > start, "a new text is a change");
    assert_eq!(clip.change_id().unwrap(), first, "the same text read again is no change");

    fake.put(Held::Text("a.md".into()));
    assert_eq!(clip.change_id().unwrap(), first, "the same text written again is no change");

    fake.put(Held::Text("b.md".into()));
    let second = clip.change_id().unwrap();
    assert!(second > first, "a different text is a change");

    // A read with no text may be one that failed while the clipboard changed hands: it changes nothing, or an
    // unchanged text around it would count twice.
    fake.put(Held::Png(vec![1, 2, 3]));
    assert_eq!(clip.change_id().unwrap(), second, "no text read is no change");
    fake.put(Held::Empty);
    assert_eq!(clip.change_id().unwrap(), second, "no text read is no change");

    fake.put(Held::Text("b.md".into()));
    assert_eq!(clip.change_id().unwrap(), second, "the text read before the textless reads is no change");
    fake.put(Held::Text("c.md".into()));
    assert!(clip.change_id().unwrap() > second, "a different text after textless reads is a change");
}

#[test]
fn own_copy_is_recognised_across_instances() {
    let dir = tempfile::tempdir().unwrap();
    let mark = mark_in(&dir);
    let fake = Fake::default();
    let viewer = clipboard(&fake, &mark);
    let watcher = clipboard(&fake, &mark);

    // Each look starts with `change_id`, as the watcher's tick does (`cli::watch::selected_text`).
    watcher.change_id().unwrap();
    assert!(!watcher.is_peek_copy(), "no mark file yet");
    fake.put(Held::Text("notes/plan.md".into()));
    watcher.change_id().unwrap();
    assert!(!watcher.is_peek_copy(), "a text peek never copied, and no mark file");

    CopyHandler::<str>::copy(&viewer, "selected words").unwrap();
    assert_eq!(fake.held(), Held::Text("selected words".into()));
    watcher.change_id().unwrap();
    assert_eq!(watcher.text().as_deref(), Some("selected words"));
    assert!(watcher.is_peek_copy(), "the viewer's copy, seen by the watcher");

    fake.put(Held::Text("selected words, edited".into()));
    watcher.change_id().unwrap();
    assert!(!watcher.is_peek_copy(), "another program's text");

    fake.put(Held::Empty);
    watcher.change_id().unwrap();
    assert!(!watcher.is_peek_copy(), "an empty clipboard");
}

#[test]
fn a_look_reads_the_clipboard_once() {
    let dir = tempfile::tempdir().unwrap();
    let mark = mark_in(&dir);
    let fake = Fake::default();
    let viewer = clipboard(&fake, &mark);
    let watcher = clipboard(&fake, &mark);

    CopyHandler::<str>::copy(&viewer, "peek's words").unwrap();
    watcher.change_id().unwrap();
    let reads = fake.reads();
    // Another program copies between the tick's calls: the tick still answers from the one read `change_id` made,
    // so `is_peek_copy` and `text` agree about which text they judge.
    fake.put(Held::Text("their words".into()));
    assert!(watcher.is_peek_copy());
    assert_eq!(watcher.text().as_deref(), Some("peek's words"));
    assert_eq!(fake.reads(), reads, "text and is_peek_copy read nothing");

    let before = watcher.change_id().unwrap();
    assert_eq!(watcher.text().as_deref(), Some("their words"), "the next look sees the change");
    assert!(!watcher.is_peek_copy());
    fake.put(Held::Png(vec![1]));
    assert_eq!(watcher.change_id().unwrap(), before);
    assert_eq!(watcher.text(), None, "an image has no text, though it is no change");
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
    fn get_text(&self) -> Option<String> {
        self.0.get_text()
    }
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
    assert_eq!(clip.change_id().unwrap(), clip.change_id().unwrap(), "a released clipboard reads no change");
}
