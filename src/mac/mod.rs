//! macOS adapters behind `base::platform`'s traits: the hidden WebKit view (`webview`), the main loop (`main_loop`),
//! system values (`system`), and the pasteboard (`clipboard`). They import only `base`;
//! `platform` puts them together with the adapters the composition module builds from the other folders.
pub mod clipboard;
pub mod main_loop;
pub mod system;
pub mod webview;

use crate::base::platform::{CopyHandler, FileWatch, ImageTransport, Opener, Platform, Png, Tty};
use objc2::MainThreadMarker;
use std::rc::Rc;
use std::sync::Arc;

/// The macOS platform: WebKit, the main dispatch queue and AppKit's values, with the terminal `tty`, the tile
/// transport `images` (the web view stashes its snapshots there), the file watch `watch`, the opener `opener` and the
/// clipboard copies `copy_text` and `copy_image`, which the composition module chose. The application is made first
/// (`MacLoop::new`), before AppKit is asked for values. Call it on the main thread, as `main` runs.
pub fn platform(
    tty: Arc<dyn Tty + Send + Sync>,
    images: Rc<dyn ImageTransport>,
    watch: Rc<dyn FileWatch>,
    opener: Arc<dyn Opener + Send + Sync>,
    copy_text: Option<Rc<dyn CopyHandler<str>>>,
    copy_image: Option<Rc<dyn CopyHandler<Png>>>,
) -> Platform {
    let mtm = MainThreadMarker::new().expect("the macOS platform is made on the main thread");
    let main = Rc::new(main_loop::MacLoop::new(mtm));
    Platform {
        web: Rc::new(webview::MacWebView::new(mtm, images.clone())),
        main,
        system: Rc::new(system::MacSystem::new(mtm)),
        watch,
        opener,
        tty,
        images,
        copy_text,
        copy_image,
    }
}
