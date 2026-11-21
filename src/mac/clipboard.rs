//! The clipboard: a PNG or text put on it (screenshots, selections), and the watcher's view of it (select to open).
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString};
use objc2_foundation::{NSData, NSString};
use std::path::Path;

/// The general pasteboard: what `cli::watch::run` looks at, and where the viewer copies. Each look runs in its own
/// autorelease pool: the watcher runs for hours without an event loop to drain one.
pub struct Pasteboard;

impl crate::base::platform::Clipboard for Pasteboard {
    fn change_count(&self) -> isize {
        autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount())
    }

    fn text(&self) -> Option<String> {
        autoreleasepool(|_| {
            let text = NSPasteboard::generalPasteboard().stringForType(unsafe { NSPasteboardTypeString })?;
            Some(text.to_string())
        })
    }

    fn from_peek(&self) -> bool {
        autoreleasepool(|_| {
            NSPasteboard::generalPasteboard()
                .types()
                .is_some_and(|types| types.iter().any(|t| t.to_string() == crate::base::platform::PEEK_COPY_TYPE))
        })
    }

    /// Plain text, with peek's private mark next to it so the watcher does not take the copy for a path to open.
    fn copy_text(&self, text: &str) -> bool {
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        let mark = NSString::from_str(crate::base::platform::PEEK_COPY_TYPE);
        board.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString })
            && board.setString_forType(&NSString::from_str("1"), &mark)
    }

    fn copy_png(&self, path: &Path) -> bool {
        let Ok(bytes) = std::fs::read(path) else { return false };
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        board.setData_forType(Some(&NSData::with_bytes(&bytes)), unsafe { NSPasteboardTypePNG })
    }
}
