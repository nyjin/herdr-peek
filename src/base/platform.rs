//! What peek needs from the platform, as traits an adapter implements (`mac/`, `unix/`, `portable/`, `cdp/`,
//! `linux/`, `wsl/`), held together in one `Platform` of trait objects: the web view, the main loop, system values,
//! file change events, the opener, the terminal, the image transport, and the copies (`CopyHandler<str>` and
//! `CopyHandler<Png>`, each absent where the session cannot make it). The select-to-open watcher gets its
//! `ClipboardWatcher` on its own. The composition module (`compose`) picks which adapter serves each trait, or none.
//!
//! peek runs on macOS, on Linux, in WSL2 and over SSH, so no trait assumes what only a native desktop has: a
//! clipboard change counter (an adapter without one derives it by comparing the text), a clipboard of the user's at
//! all (over SSH there is none to watch, and text copies go as OSC 52), or an opener that reaches the user's browser
//! (over SSH the address is shown in a herdr notification).
use crate::base::geom::Geometry;
use std::any::Any;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

/// Where a snapshot's pixels go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sink {
    /// A tile image for the terminal, through the `ImageTransport`.
    Tile,
    /// A PNG file at this path (screen pixels).
    Png(PathBuf),
}

/// A snapshot's result, or pixels stashed for the terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Payload {
    /// In POSIX shared memory under `name`, as RGB: `ansi::transmit_shm` sends it (the terminal reads and unlinks it).
    Shm { name: String, w: u32, h: u32 },
    /// In memory (3 bytes a pixel), for `ansi::transmit_direct_rgb` where there is no shared memory.
    Rgb { w: u32, h: u32, bytes: Vec<u8> },
    Png(PathBuf),
}

/// The hidden web view pages are rendered in. Main thread only; every answer comes back through a callback on the
/// main loop.
pub trait WebView {
    /// Load the page at `url` (a `file://` URL); a URL that does not parse fails at once. Readiness is the page's own
    /// to report (the core polls it).
    fn load(&self, url: &str) -> Result<(), String>;
    /// Run `js`, which evaluates to a string, and hand its result to `done` (`None` on an error).
    fn eval(&self, js: &str, done: Box<dyn FnOnce(Option<String>)>);
    /// Size the view in points: `w_pt` wide and a tile (`h_pt`) tall, plus `geom::slack` of its page zoom.
    fn set_frame(&self, w_pt: f64, h_pt: f64);
    /// Set the page zoom in percent; the tile the view holds stays as tall, and the slack follows the zoom.
    fn set_zoom(&self, pct: u32);
    /// The pane's device pixel ratio: what the page's `devicePixelRatio` reads, and what its `srcset` and
    /// `resolution` media queries choose for. A view that follows its screen's own (WKWebView) needs nothing.
    fn set_dpr(&self, dpr: f64);
    /// The view's size in points, the slack included.
    fn frame(&self) -> (f64, f64);
    /// The page zoom (1.0 is 100 %).
    fn zoom(&self) -> f64;
    /// Snapshot `rect_pt` (`[x, y, w, h]` in view points, inside the frame; an adapter that cannot snapshot a
    /// rectangle crops the visible area) into `sink`, rendered at `out_px`: the pane's density, which need not be the
    /// screen's, so the page is rendered `out_px.0` px wide, not scaled up or down from another density. For a tile,
    /// `out_px` is the tile's size: the band fills its top rows (`geom::image_rows`, from the band's height and the
    /// view's tile height) and `bg` the rest; for a PNG, the image's size. `done` gets the payload, or why the snapshot
    /// failed; it is called once whatever happens.
    fn snapshot(
        &self,
        rect_pt: [f64; 4],
        out_px: (u32, u32),
        bg: [u8; 3],
        sink: Sink,
        done: Box<dyn FnOnce(Result<Payload, String>)>,
    );
}

/// Posts work to the main loop from any thread (`MainLoop::poster`).
pub type Poster = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

/// The loop everything runs on: viewer state, the web view and the terminal output live on its thread.
pub trait MainLoop {
    fn post(&self, f: Box<dyn FnOnce() + Send>);
    /// Run `f` on the loop after `ms` milliseconds; called on the loop's thread.
    fn after(&self, ms: u64, f: Box<dyn FnOnce()>);
    /// Run the loop; does not return.
    fn run(&self);
    /// A handle other threads post with (the input, state and font threads, file events).
    fn poster(&self) -> Poster;
}

/// What the system says at start.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemValues {
    /// The backing scales of the connected screens (`Density`): what the starting `dpr` is chosen among.
    pub scales: Vec<f64>,
    /// Device pixels per point of the screen showing the terminal's window at start (the viewer then follows the
    /// pane's cells: `Viewport::follow_cells`).
    pub dpr: f64,
    /// The system's appearance is dark: the page theme when the terminal does not answer with its background.
    pub dark: bool,
    pub double_click_ms: f64,
    /// The font size to assume when the terminal tells none, so the starting `dpr` can still be chosen from the cell
    /// height (`Density::scale_for`): 14 pt on Linux, where terminals other than Ghostty say no size; `None` on macOS,
    /// which keeps the system's `dpr` then.
    pub default_font_pt: Option<f64>,
}

/// The local wall-clock time, for file names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

pub trait System {
    fn values(&self) -> SystemValues;
    /// The local time, the same on every Unix (`base::time`).
    fn local_time(&self) -> LocalTime {
        crate::base::time::local_time()
    }
}

/// The terminal the viewer runs in. `read` blocks for up to its timeout, so it runs on an input thread.
pub trait Tty {
    /// Raw mode until the returned guard is dropped (it restores the mode found).
    fn raw(&self) -> Box<dyn Any + Send>;
    /// The pane's cells and pixels.
    fn size(&self) -> Geometry;
    /// Whether the pane reports its size in pixels yet (herdr sends it a moment after the pane starts).
    fn pixel_size_known(&self) -> bool;
    /// Whether the pane changed size since the last call (takes the flag).
    fn resized(&self) -> bool;
    /// Whether the process was asked to stop (SIGINT, SIGTERM or SIGHUP) since the last call (takes the flag). An
    /// adapter ends the process itself if the caller has not quit shortly after.
    fn interrupted(&self) -> bool;
    /// What arrives within `timeout_ms`; empty when nothing did, or when the input has closed (`closed`).
    fn read(&self, timeout_ms: u64) -> Vec<u8>;
    /// The input has closed (the pane went).
    fn closed(&self) -> bool;
    /// Write `s` to the terminal and flush it. Errors are ignored: a pane that went cannot be told.
    fn write(&self, s: &str);
}

/// Pixels stashed under a name for the terminal to read, and freed when the terminal will not.
pub trait ImageTransport {
    /// A `w` x `h` RGBA buffer that `fill` draws into (CoreGraphics draws RGBA), stashed as RGB, the drawn alpha
    /// dropped: tiles are opaque. Or why it could not be made.
    fn stash(&self, w: u32, h: u32, fill: &mut dyn FnMut(&mut [u8])) -> Result<Payload, String>;
    /// Free a payload the terminal was never sent.
    fn discard(&self, payload: &Payload);
}

/// The system clipboard as the select-to-open watcher sees it. The watcher (`cli::watch::selected_text`) orders the
/// calls: the change id, then the marker, then peek's own copy, then the text, then the id and the marker again.
pub trait ClipboardWatcher {
    /// A number that changes with every write to the clipboard. Cheap, and reads no contents: macOS and Windows count
    /// writes, and on Linux the watcher counts the owner changes X11 or Wayland announce. `Err` says why the
    /// clipboard can no longer be seen at all (WSL's PowerShell host has stopped), and the watcher stops on it; a
    /// look that merely failed is no error.
    fn change_id(&self) -> Result<u64, String>;
    /// The "do not record" type name this change carries, read without the content; `None` when unmarked. Password
    /// managers mark their copies so for programs that watch the clipboard; the lists are the adapters'.
    fn marker(&self) -> Option<String>;
    /// The clipboard's text, read only when the feature wants it, and at most once per change.
    fn text(&self) -> Option<String>;
    /// Whether the clipboard holds peek's own copy (on macOS it carries `PEEK_COPY_TYPE`).
    fn is_peek_copy(&self) -> bool;
    /// Whether the same copy can come back as a new change without anyone copying (a clipboard manager taking it over
    /// as the new owner, on X11 and Wayland): then a text equal to the last one used is no new selection.
    fn reoffers(&self) -> bool {
        false
    }
}

/// Copies one kind of content to the clipboard: text (`str`) or an image (`Png`). An environment that cannot copy a
/// kind has no handler for it (`None` in the `Platform`).
pub trait CopyHandler<T: ?Sized> {
    /// Put `item` on the clipboard as peek's own copy; or why not.
    fn copy(&self, item: &T) -> Result<(), String>;
}

/// A PNG file to copy as an image, so that a path is never mistaken for text to copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Png(pub PathBuf);

/// Why a copy did not happen, as the driver reports it to the core.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyError {
    /// The platform has no handler for this kind of content here.
    NotAvailable,
    /// The handler tried and failed, with its cause.
    Failed(String),
}

/// The private pasteboard type peek's own copies carry, next to the text. herdr's next copy clears it, as any write
/// to the pasteboard does.
pub const PEEK_COPY_TYPE: &str = "local.peek.copy";

/// File change events for one file.
pub trait FileWatch {
    /// Watch `path`; `on_change` runs (on another thread) once a burst of changes has settled and the file really
    /// differs. Dropping the returned guard stops the watch; a watch that could not start is a guard that does nothing.
    fn watch(&self, path: &Path, on_change: Box<dyn Fn() + Send>) -> Box<dyn Any>;
}

/// Opens a web address or a file in the user's browser or default app, or, where none can be reached, shows the
/// address for the user to open on their own machine. The composition module picks which (`$PEEK_OPEN` first).
pub trait Opener {
    /// Open `target`; a command opener waits for its command (`open` and `xdg-open` hand the target over and exit).
    fn open(&self, target: &str) -> io::Result<()>;
}

/// The platform, as the entry point builds it. Trait objects, no generics. The adapters that threads other than the
/// main one use are `Arc` and `Send + Sync`: the opener (run off the main thread so it never holds the loop up) and
/// the terminal (the input thread); threads post to the loop through `MainLoop::poster`.
#[derive(Clone)]
pub struct Platform {
    pub web: Rc<dyn WebView>,
    pub main: Rc<dyn MainLoop>,
    pub system: Rc<dyn System>,
    pub watch: Rc<dyn FileWatch>,
    pub opener: Arc<dyn Opener + Send + Sync>,
    /// Read on the input thread.
    pub tty: Arc<dyn Tty + Send + Sync>,
    pub images: Rc<dyn ImageTransport>,
    /// Copies a selection's text; `None` where text cannot be copied.
    pub copy_text: Option<Rc<dyn CopyHandler<str>>>,
    /// Copies a screenshot; `None` where images cannot be copied (the screenshot is still saved).
    pub copy_image: Option<Rc<dyn CopyHandler<Png>>>,
}
