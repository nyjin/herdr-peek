//! The clipboard: a PNG or text put on it (screenshots, selections), and the watcher's view of it (select to open).
use crate::base::platform::{ClipboardWatcher, CopyHandler, Png, PEEK_COPY_TYPE};
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString};
use objc2_foundation::{NSData, NSString};

/// The general pasteboard: what `cli::watch::run` looks at, and where the viewer copies text and images. Each look
/// runs in its own autorelease pool: the watcher runs for hours without an event loop to drain one.
pub struct Pasteboard;

impl ClipboardWatcher for Pasteboard {
    /// The pasteboard's change count.
    fn change_id(&self) -> Result<u64, String> {
        Ok(autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount()) as u64)
    }

    /// None yet: the lists come with their adapters.
    fn marker(&self) -> Option<String> {
        None
    }

    fn text(&self) -> Option<String> {
        autoreleasepool(|_| {
            let text = NSPasteboard::generalPasteboard().stringForType(unsafe { NSPasteboardTypeString })?;
            Some(text.to_string())
        })
    }

    /// The pasteboard carries `PEEK_COPY_TYPE`.
    fn is_peek_copy(&self) -> bool {
        autoreleasepool(|_| {
            NSPasteboard::generalPasteboard()
                .types()
                .is_some_and(|types| types.iter().any(|t| t.to_string() == PEEK_COPY_TYPE))
        })
    }
}

impl CopyHandler<str> for Pasteboard {
    /// Plain text, with peek's private mark next to it so the watcher does not take the copy for a path to open.
    fn copy(&self, text: &str) -> Result<(), String> {
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        let mark = NSString::from_str(PEEK_COPY_TYPE);
        let ok = board.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString })
            && board.setString_forType(&NSString::from_str("1"), &mark);
        ok.then_some(()).ok_or_else(|| "the clipboard refused the text".to_string())
    }
}

impl CopyHandler<Png> for Pasteboard {
    /// The PNG file's bytes as an image; or why not (it could not be read, or was refused).
    fn copy(&self, png: &Png) -> Result<(), String> {
        let bytes = std::fs::read(&png.0).map_err(|e| e.to_string())?;
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        let ok = board.setData_forType(Some(&NSData::with_bytes(&bytes)), unsafe { NSPasteboardTypePNG });
        ok.then_some(()).ok_or_else(|| "the clipboard refused the image".to_string())
    }
}
