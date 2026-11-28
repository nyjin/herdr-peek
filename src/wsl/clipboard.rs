//! The Windows clipboard, through the PowerShell host: text and PNG copies for the viewer, and the select-to-open
//! watcher's view of it. Windows counts clipboard writes (`SEQ`), so that is the change id. peek's own copy is
//! recognised through the mark file, as on desktop Linux (`base::copy_mark`), with line ends made LF first: Windows
//! may hand back CR LF where peek wrote LF.
//!
//! A watcher's look reads the text at most once: `text` and `is_peek_copy` answer from one `GET` per sequence
//! number, so the two agree about which text they judge.
use super::host::{decode_text, encode_text, Host};
use super::{windows_path, wslpath};
use crate::base::copy_mark;
use crate::base::platform::{ClipboardWatcher, CopyHandler, Png};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

/// The last sequence number `change_id` saw, and the text read for it, once read.
#[derive(Default)]
struct Look {
    seq: u64,
    text: Option<Option<String>>,
}

pub struct WinClipboard {
    host: Arc<Mutex<Host>>,
    mark_file: PathBuf,
    wslpath: Vec<String>,
    look: Mutex<Look>,
}

impl WinClipboard {
    /// The clipboard behind `host`, marking peek's copies in `mark_file` (shared by every peek process).
    pub fn new(host: Arc<Mutex<Host>>, mark_file: PathBuf) -> WinClipboard {
        WinClipboard { host, mark_file, wslpath: wslpath(), look: Mutex::new(Look::default()) }
    }

    /// With `wslpath` as the command that names a PNG's path for Windows (`wslpath` itself by default).
    pub fn with_wslpath(self, wslpath: Vec<String>) -> WinClipboard {
        WinClipboard { wslpath, ..self }
    }

    fn call(&self, line: &str) -> Result<String, String> {
        self.host.lock().unwrap_or_else(|e| e.into_inner()).call(line)
    }

    fn look(&self) -> MutexGuard<'_, Look> {
        self.look.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// `text` with CR LF line ends made LF, for the mark.
fn lf(text: &str) -> String {
    text.replace("\r\n", "\n")
}

impl ClipboardWatcher for WinClipboard {
    /// Windows' clipboard sequence number; the last one seen when a request failed but the host will start again,
    /// and `Err` once it has stopped (`Host::stopped`).
    fn change_id(&self) -> Result<u64, String> {
        let (seq, stopped) = {
            let mut host = self.host.lock().unwrap_or_else(|e| e.into_inner());
            let seq = host.call("SEQ");
            (seq, host.stopped())
        };
        let seq = match seq {
            Ok(v) => v.trim().parse::<u64>().ok(),
            Err(why) if stopped => return Err(format!("the PowerShell host has stopped: {why}")),
            Err(_) => None,
        };
        let mut look = self.look();
        if let Some(seq) = seq.filter(|s| *s != look.seq) {
            *look = Look { seq, text: None };
        }
        Ok(look.seq)
    }

    /// The text for the sequence number `change_id` saw, read once.
    fn text(&self) -> Option<String> {
        let mut look = self.look();
        if look.text.is_none() {
            let read = self.call("GET").ok().filter(|v| !v.is_empty()).and_then(|v| decode_text(&v));
            look.text = Some(read);
        }
        look.text.clone().flatten()
    }

    /// That text is exactly the text peek last copied, in this process or another.
    fn is_peek_copy(&self) -> bool {
        self.text().is_some_and(|text| copy_mark::holds(&self.mark_file, &lf(&text)))
    }
}

impl CopyHandler<str> for WinClipboard {
    /// Plain text. The mark is written first: a watcher reading the clipboard in between would otherwise take the
    /// copy for a selection to open. Without a mark nothing is copied.
    fn copy(&self, text: &str) -> Result<(), String> {
        copy_mark::write(&self.mark_file, &lf(text))?;
        self.call(&format!("SET {}", encode_text(text))).map(drop)
    }
}

impl CopyHandler<Png> for WinClipboard {
    /// The PNG file's image, by its Windows path; or why not.
    fn copy(&self, png: &Png) -> Result<(), String> {
        let path = windows_path(&self.wslpath, &png.0)?;
        self.call(&format!("SETPNG {path}")).map(drop)
    }
}
