//! What peek needs from the platform, as traits a platform module implements: the system clipboard and the token
//! store.
use std::io;

/// The system clipboard as the watcher sees it.
pub trait Clipboard {
    /// Goes up with every write to the clipboard; reading it does not read the contents.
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
