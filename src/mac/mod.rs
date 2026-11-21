//! macOS adapters behind `base::platform`'s traits: the hidden WebKit view (`webview`), the main loop (`main_loop`),
//! system values (`system`), the pasteboard (`clipboard`) and the Keychain (`keychain`). They import only `base`.
//! `viewer` is the viewer's entry point until the driver owns the loop (Task 12).
pub mod clipboard;
pub mod keychain;
pub mod main_loop;
pub mod system;
pub mod viewer;
pub mod webview;
