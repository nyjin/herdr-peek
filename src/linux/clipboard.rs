//! The desktop clipboard on X11 and Wayland: text and PNG copies for the viewer, and the select-to-open watcher's
//! view of it. Neither system counts changes, so the change id is derived by comparing the text read. Neither can
//! carry a private mark next to a copy as macOS's pasteboard does, and the viewer (which copies) and the watcher
//! (which watches) are separate processes, so peek's own copy is recognised through a mark file: the SHA-256 of the
//! text peek last copied, never the text. The composition root injects the mark file's path and the backend.
//!
//! A watcher's look reads the clipboard once: `change_id` reads the text, and `text` and `is_peek_copy` answer from
//! that read, so no change of owner falls between the three calls of one tick.
use crate::base::fsutil::write_atomic;
use crate::base::platform::{ClipboardWatcher, CopyHandler, Png};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Mutex;

/// The system clipboard as `DesktopClipboard` uses it. Only `linux/` implements it (`SystemBackend`), and only the
/// composition root and the tests hand one over; it is public for that alone.
pub trait ClipBackend {
    /// The clipboard's text; `None` when it holds none (empty, an image) or cannot be read.
    fn get_text(&self) -> Option<String>;
    /// Put text on the clipboard; or why not.
    fn set_text(&self, t: &str) -> Result<(), String>;
    /// Put a PNG's image on the clipboard; or why not.
    fn set_png(&self, png: &[u8]) -> Result<(), String>;
}

/// What `change_id` read last, the last text it counted, and the change id.
#[derive(Default)]
struct Seen {
    read: Option<String>,
    counted: Option<String>,
    id: u64,
}

/// The clipboard the viewer copies to and the watcher watches, one per process.
pub struct DesktopClipboard {
    backend: Box<dyn ClipBackend + Send>,
    mark_file: PathBuf,
    seen: Mutex<Seen>,
}

impl DesktopClipboard {
    /// The clipboard behind `backend`, marking peek's copies in `mark_file` (shared by every peek process).
    pub fn new(backend: Box<dyn ClipBackend + Send>, mark_file: PathBuf) -> DesktopClipboard {
        DesktopClipboard { backend, mark_file, seen: Mutex::new(Seen::default()) }
    }
}

/// The mark for `text`: its SHA-256 in hex.
fn mark_of(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

impl ClipboardWatcher for DesktopClipboard {
    /// Grows by one each time the text read differs from the last text read. A read with no text (an image, an empty
    /// clipboard, or a read that failed while the clipboard changed hands) changes nothing: counted, a failed read
    /// amid an unchanged text would count twice and open that text again. So the same text copied again after an
    /// image is no change.
    fn change_id(&self) -> u64 {
        let read = self.backend.get_text();
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if read.is_some() && read != seen.counted {
            seen.counted = read.clone();
            seen.id += 1;
        }
        seen.read = read;
        seen.id
    }

    /// The text `change_id` read last.
    fn text(&self) -> Option<String> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).read.clone()
    }

    /// The text `change_id` read last is exactly the text peek last copied, in this process or another.
    fn is_peek_copy(&self) -> bool {
        let Some(text) = self.text() else { return false };
        std::fs::read_to_string(&self.mark_file).is_ok_and(|mark| mark.trim() == mark_of(&text))
    }
}

impl CopyHandler<str> for DesktopClipboard {
    /// Plain text. The mark is written first: a watcher reading the clipboard in between would otherwise take the
    /// copy for a selection to open. Without a mark nothing is copied.
    fn copy(&self, text: &str) -> Result<(), String> {
        write_atomic(&self.mark_file, mark_of(text).as_bytes())
            .map_err(|e| format!("could not write peek's copy mark {}: {e}", self.mark_file.display()))?;
        self.backend.set_text(text)
    }
}

impl CopyHandler<Png> for DesktopClipboard {
    /// The PNG file's image; or why not (it could not be read, or was refused).
    fn copy(&self, png: &Png) -> Result<(), String> {
        let bytes = std::fs::read(&png.0).map_err(|e| format!("{}: {e}", png.0.display()))?;
        self.backend.set_png(&bytes)
    }
}

/// The real clipboard, through `arboard`: Wayland's data-control protocol when `WAYLAND_DISPLAY` is set and the
/// compositor has it, else X11 (XWayland too). One handle for the process's life: on X11 and Wayland the program
/// that copied serves the copy, so it lasts while this lives (or a clipboard manager takes it over).
#[cfg(target_os = "linux")]
pub struct SystemBackend(Mutex<arboard::Clipboard>);

#[cfg(target_os = "linux")]
impl SystemBackend {
    /// Connects to the display's clipboard; or why it cannot (no X11 or Wayland display reachable).
    pub fn new() -> Result<SystemBackend, String> {
        let clip = arboard::Clipboard::new().map_err(|e| format!("no X11 or Wayland clipboard: {e}"))?;
        Ok(SystemBackend(Mutex::new(clip)))
    }

    fn clipboard(&self) -> std::sync::MutexGuard<'_, arboard::Clipboard> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(target_os = "linux")]
impl ClipBackend for SystemBackend {
    fn get_text(&self) -> Option<String> {
        self.clipboard().get_text().ok()
    }

    fn set_text(&self, t: &str) -> Result<(), String> {
        self.clipboard().set_text(t).map_err(|e| e.to_string())
    }

    /// arboard takes pixels and serves them as `image/png`.
    fn set_png(&self, png: &[u8]) -> Result<(), String> {
        let (width, height, rgba) = crate::base::image::decode_png(png)?;
        let image = arboard::ImageData { width, height, bytes: rgba.into() };
        self.clipboard().set_image(image).map_err(|e| e.to_string())
    }
}
