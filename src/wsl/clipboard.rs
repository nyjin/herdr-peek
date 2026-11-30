//! The Windows clipboard, through the PowerShell host: text and PNG copies for the viewer, and the select-to-open
//! watcher's view of it. Windows counts clipboard writes (`SEQ`), so that is the change id. peek's own copy is
//! recognised through the mark file, as on desktop Linux (`base::copy_mark`), with line ends made LF first: Windows
//! may hand back CR LF where peek wrote LF.
//!
//! A watcher's look reads the text at most once, and only when the watcher wants it: `change_id` asks for the
//! sequence number alone (`SEQ`), and `marker`, `text` and `is_peek_copy` answer from one `LOOK` per change, which
//! gives the sequence number and the text together. The host checks the copy's formats first: one marked
//! `ExcludeClipboardContentFromMonitorProcessing` (Windows' "do not record" format for clipboard watchers) comes back
//! as that name, and its text is never read. When another program copied between the two, `LOOK`'s number is newer
//! than the one `change_id` gave; the text read is that newer copy's, so the next `change_id` gives no change for
//! that number (the id it gave before), and the copy is not seen twice.
use super::host::{decode_text, encode_text, Host};
use super::{windows_path, wslpath};
use crate::base::copy_mark;
use crate::base::platform::{ClipboardWatcher, CopyHandler, Png};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

/// The change id `change_id` last gave, the sequence number the look stands at, and what `LOOK` found for it, once
/// asked. `seq` runs ahead of `id` when `LOOK` found a newer copy than `SEQ` had.
#[derive(Default)]
struct Look {
    id: u64,
    seq: u64,
    found: Option<Found>,
}

/// One `LOOK`'s answer: the "do not record" format the copy carries, or its text (neither when it holds no text).
#[derive(Clone, Default)]
struct Found {
    marker: Option<String>,
    text: Option<String>,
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

    /// What this change holds, asked once (`LOOK`).
    fn found(&self) -> Found {
        let mut look = self.look();
        if look.found.is_none() {
            let answer = self.call("LOOK").ok();
            let (seq, rest) = match answer.as_deref().map(str::trim).map(|a| a.split_once(' ').unwrap_or((a, ""))) {
                Some((seq, rest)) => (seq.parse::<u64>().ok(), rest),
                None => (None, ""),
            };
            if let Some(seq) = seq {
                look.seq = seq;
            }
            look.found = Some(match rest.strip_prefix('!') {
                Some(format) => Found { marker: Some(format.to_string()), text: None },
                None => Found { marker: None, text: Some(rest).filter(|v| !v.is_empty()).and_then(decode_text) },
            });
        }
        look.found.clone().unwrap_or_default()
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
            *look = Look { id: seq, seq, found: None };
        }
        Ok(look.id)
    }

    /// The format `LOOK` found marking this change "do not record"; the host then read no text.
    fn marker(&self) -> Option<String> {
        self.found().marker
    }

    /// The text at this change, read once (`LOOK`); none for a marked copy.
    fn text(&self) -> Option<String> {
        self.found().text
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
    /// The PNG file's image, by its Windows path (in base64, so no console code page touches it); or why not.
    fn copy(&self, png: &Png) -> Result<(), String> {
        let path = windows_path(&self.wslpath, &png.0)?;
        self.call(&format!("SETPNG {}", encode_text(&path))).map(drop)
    }
}
