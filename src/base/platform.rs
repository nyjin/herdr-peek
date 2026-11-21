//! What peek needs from the platform, as traits a platform module implements: the system clipboard, the token
//! store, file change events and the opener.
//!
//! peek is also meant to run under WSL2 (herdr and peek in WSL, shown in WezTerm on Windows), so no trait assumes
//! what only a native desktop has: a clipboard change counter (an adapter without one derives it by comparing the
//! contents), a running keyring, or an `open` that reaches the user's browser (`$PEEK_OPEN` names another).
use std::any::Any;
use std::io;
use std::path::Path;

/// The system clipboard as the watcher sees it.
pub trait Clipboard {
    /// Changes with every write to the clipboard; reading it does not read the contents. An adapter without a native
    /// counter derives one (it compares the contents, or watches the host's clipboard).
    fn change_count(&self) -> isize;
    fn text(&self) -> Option<String>;
    /// Whether the clipboard's current contents were put there by peek itself (they carry `PEEK_COPY_TYPE`).
    fn from_peek(&self) -> bool {
        false
    }
}

/// The private pasteboard type peek's own copies carry, next to the text. herdr's next copy clears it, as any write
/// to the pasteboard does.
pub const PEEK_COPY_TYPE: &str = "local.peek.copy";

/// Key `github` holds a GitHub token.
pub trait TokenStore {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&self, key: &str, value: &str) -> io::Result<()>;
}

/// File change events for one file.
pub trait FileWatch {
    /// Watch `path`; `on_change` runs (on another thread) once a burst of changes has settled and the file really
    /// differs. Dropping the returned guard stops the watch; a watch that could not start is a guard that does nothing.
    fn watch(&self, path: &Path, on_change: Box<dyn Fn() + Send>) -> Box<dyn Any>;
}

/// Opens a web address or a file in the user's browser or default app.
pub trait Opener {
    /// `$PEEK_OPEN` first (split on whitespace, the target appended), else the system's opener; waits for the
    /// command (`open` and `xdg-open` hand the target over and exit).
    fn open(&self, target: &str) -> io::Result<()>;
}
