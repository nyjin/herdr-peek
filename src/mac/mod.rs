//! macOS adapters behind `base::platform`'s traits: the hidden WebKit view (`webview`), the main loop (`main_loop`),
//! system values (`system`), the pasteboard (`clipboard`) and the Keychain (`keychain`). They import only `base`;
//! `platform` puts them together with the adapters the entry point builds from the other folders.
pub mod clipboard;
pub mod keychain;
pub mod main_loop;
pub mod system;
pub mod webview;

use crate::base::platform::{FileWatch, ImageTransport, Opener, Platform, Tty};
use objc2::MainThreadMarker;
use std::rc::Rc;
use std::sync::Arc;

/// The macOS platform: WebKit, the main dispatch queue, AppKit's values, the pasteboard and the Keychain, with the
/// terminal `tty`, the tile transport `images` (the web view stashes its snapshots there), the file watch `watch` and
/// the opener `opener`, which are not macOS's own. The application is made first (`MacLoop::new`), before AppKit is
/// asked for values. Call it on the main thread, as `main` runs.
pub fn platform(
    tty: Arc<dyn Tty + Send + Sync>,
    images: Rc<dyn ImageTransport>,
    watch: Rc<dyn FileWatch>,
    opener: Arc<dyn Opener + Send + Sync>,
) -> Platform {
    let mtm = MainThreadMarker::new().expect("the macOS platform is made on the main thread");
    let main = Rc::new(main_loop::MacLoop::new(mtm));
    Platform {
        web: Rc::new(webview::MacWebView::new(mtm, images.clone())),
        main,
        system: Rc::new(system::MacSystem::new(mtm)),
        clipboard: Rc::new(clipboard::Pasteboard),
        tokens: Arc::new(keychain::Keychain),
        watch,
        opener,
        tty,
        images,
    }
}
