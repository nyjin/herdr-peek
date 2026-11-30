//! The desktop clipboard on X11 and Wayland that the viewer copies text and PNGs to. Neither system can carry a
//! private mark next to a copy as macOS's pasteboard does, and the viewer (which copies) and the watcher (which
//! watches, `clip_watch`) are separate processes, so peek's own copy is recognised through a mark file
//! (`base::copy_mark`): the SHA-256 of the text peek last copied, never the text. The composition root injects the
//! mark file's path and the backend.
use crate::base::copy_mark;
use crate::base::platform::{CopyHandler, Png};
use std::path::PathBuf;
use std::sync::Mutex;

/// The system clipboard as `DesktopClipboard` uses it. Only `linux/` implements it (`SystemBackend`), and only the
/// composition root and the tests hand one over; it is public for that alone.
pub trait ClipBackend {
    /// Put text on the clipboard; or why not.
    fn set_text(&self, t: &str) -> Result<(), String>;
    /// Put a PNG's image on the clipboard; or why not.
    fn set_png(&self, png: &[u8]) -> Result<(), String>;
}

/// A copy's error after `release`.
const RELEASED: &str = "the clipboard was released: the viewer is exiting";

/// The clipboard the viewer copies to, one per process.
pub struct DesktopClipboard {
    /// `None` once released.
    backend: Mutex<Option<Box<dyn ClipBackend + Send>>>,
    mark_file: PathBuf,
}

impl DesktopClipboard {
    /// The clipboard behind `backend`, marking peek's copies in `mark_file` (shared by every peek process).
    pub fn new(backend: Box<dyn ClipBackend + Send>, mark_file: PathBuf) -> DesktopClipboard {
        DesktopClipboard { backend: Mutex::new(Some(backend)), mark_file }
    }

    /// Drop the backend, before the viewer exits: on X11 and Wayland a copy lives while its owner does, and the
    /// backend's drop hands it to a clipboard manager when one runs. The viewer ends by `process::exit`, which runs
    /// no drop, so the composition root calls this (`driver::before_exit`). Every copy after it fails.
    pub fn release(&self) {
        let backend = self.backend.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(backend);
    }

    /// `f` on the backend; `None` once released.
    fn with<R>(&self, f: impl FnOnce(&dyn ClipBackend) -> R) -> Option<R> {
        self.backend.lock().unwrap_or_else(|e| e.into_inner()).as_deref().map(|b| f(b as &dyn ClipBackend))
    }
}

impl CopyHandler<str> for DesktopClipboard {
    /// Plain text. The mark is written first: a watcher reading the clipboard in between would otherwise take the
    /// copy for a selection to open. Without a mark nothing is copied.
    fn copy(&self, text: &str) -> Result<(), String> {
        let marked = |b: &dyn ClipBackend| copy_mark::write(&self.mark_file, text).and_then(|()| b.set_text(text));
        self.with(marked).unwrap_or_else(|| Err(RELEASED.to_string()))
    }
}

impl CopyHandler<Png> for DesktopClipboard {
    /// The PNG file's image; or why not (it could not be read, or was refused).
    fn copy(&self, png: &Png) -> Result<(), String> {
        let bytes = std::fs::read(&png.0).map_err(|e| format!("{}: {e}", png.0.display()))?;
        self.with(|b| b.set_png(&bytes)).unwrap_or_else(|| Err(RELEASED.to_string()))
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
