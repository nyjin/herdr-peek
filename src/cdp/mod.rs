//! The CDP engine: headless Chrome over its `--remote-debugging-pipe`. `chrome` finds the browser (or downloads
//! one), `launch` starts one Chrome per viewer, `pipe` is the connection to it, and `webview` the `WebView` on it.
//! Nothing outside `cdp/` sees a CDP type. It imports only `base`.
pub mod chrome;
pub mod launch;
pub mod pipe;
pub mod webview;
