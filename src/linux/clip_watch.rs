//! The select-to-open watcher's view of the X11 and Wayland clipboard, fed by events: a backend's thread
//! (`x11_watch`, `wayland_watch`) learns of each new copy from the display server, without its content, and counts it
//! (`Changes`); the watcher then asks the copy's owner for its type names, and for its text only when no type marks
//! it "do not record" (`MARKER`). Neither system can carry a private mark next to a copy as macOS's pasteboard does,
//! so peek's own copy is recognised through the mark file (`base::copy_mark`), on the text read after the marker
//! check passed.
//!
//! Each change is asked at most once for its types and once for its text: `marker`, `is_peek_copy` and `text` answer
//! from that, so an owner that never answers costs `ASK_TIMEOUT` once per question, not once per call.
use crate::base::copy_mark;
use crate::base::platform::ClipboardWatcher;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// The type KDE's convention adds to a password manager's copy (KeePassXC sets it, with the value `secret`): its
/// presence among the offered types is enough, its value is never read.
pub const MARKER: &str = "x-kde-passwordManagerHint";

/// How long one question to the copy's owner may take before it counts as unanswered.
pub const ASK_TIMEOUT: Duration = Duration::from_millis(500);

/// What a backend can ask the current copy's owner, each question bounded by `ASK_TIMEOUT`.
pub trait Source: Send {
    /// The copy's type names (X11 targets, Wayland MIME types), without its content; `None` when there is no copy or
    /// the owner did not answer.
    fn types(&self) -> Option<Vec<String>>;
    /// The copy's text; `None` when it holds none or the owner did not answer.
    fn text(&self) -> Option<String>;
}

/// The count of copies a backend's event thread has seen, and why it stopped, once it has.
#[derive(Clone, Default)]
pub struct Changes(Arc<Counted>);

#[derive(Default)]
struct Counted {
    count: AtomicU64,
    ended: Mutex<Option<String>>,
}

impl Changes {
    /// A new copy (a new owner, a new offer, or the clipboard emptied).
    pub fn bump(&self) {
        self.0.count.fetch_add(1, Ordering::SeqCst);
    }

    /// The event thread has lost its connection: the clipboard can no longer be seen.
    pub fn end(&self, why: String) {
        *self.0.ended.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
    }

    fn get(&self) -> Result<u64, String> {
        match self.0.ended.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Some(why) => Err(why),
            None => Ok(self.0.count.load(Ordering::SeqCst)),
        }
    }
}

/// What was asked about one change: its types (`None` until asked; `Some(None)` when the owner gave none) and its
/// text, likewise.
#[derive(Default)]
struct Asked {
    id: u64,
    types: Option<Option<Vec<String>>>,
    text: Option<Option<String>>,
}

/// The clipboard as the watcher sees it on X11 or Wayland.
pub struct EventClipboard {
    changes: Changes,
    source: Box<dyn Source>,
    mark_file: PathBuf,
    asked: Mutex<Asked>,
}

impl EventClipboard {
    /// The clipboard whose copies `changes` counts and `source` asks about, peek's copies marked in `mark_file`.
    pub fn new(changes: Changes, source: Box<dyn Source>, mark_file: PathBuf) -> EventClipboard {
        EventClipboard { changes, source, mark_file, asked: Mutex::new(Asked::default()) }
    }

    /// What was asked about the current change, started afresh when the count moved.
    fn asked(&self) -> MutexGuard<'_, Asked> {
        let id = self.changes.get().unwrap_or_default();
        let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        if asked.id != id {
            *asked = Asked { id, ..Asked::default() };
        }
        asked
    }

    fn types(&self) -> Option<Vec<String>> {
        let mut asked = self.asked();
        asked.types.get_or_insert_with(|| self.source.types()).clone()
    }
}

impl ClipboardWatcher for EventClipboard {
    /// The copies counted so far; asks the owner nothing. `Err` once the event thread lost its connection.
    fn change_id(&self) -> Result<u64, String> {
        self.changes.get()
    }

    /// `MARKER`, when the copy's types carry it.
    fn marker(&self) -> Option<String> {
        self.types()?.iter().any(|t| t == MARKER).then(|| MARKER.to_string())
    }

    /// The copy's text, asked once; none when its types could not be asked (an owner that did not name them might
    /// have marked the copy) or carry the marker.
    fn text(&self) -> Option<String> {
        let mut asked = self.asked();
        let unmarked = asked.types.get_or_insert_with(|| self.source.types()).as_ref()?.iter().all(|t| t != MARKER);
        if !unmarked {
            return None;
        }
        asked.text.get_or_insert_with(|| self.source.text()).clone()
    }

    /// That text is exactly the text peek last copied, in this process or another.
    fn is_peek_copy(&self) -> bool {
        self.text().is_some_and(|text| copy_mark::holds(&self.mark_file, &text))
    }

    /// A clipboard manager may take a copy over and offer it again as a new owner.
    fn reoffers(&self) -> bool {
        true
    }
}
