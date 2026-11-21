//! macOS-only parts: the hidden WebKit renderer, the viewer loop, Keychain and clipboard (screenshots, and the
//! pasteboard the select-to-open watcher reads).
pub mod clipboard;
pub mod keychain;
pub mod render;
pub mod viewer;
