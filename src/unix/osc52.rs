//! Copying text where no clipboard of this machine is the user's (over SSH, at a console): an OSC 52 sequence
//! (`ESC ] 52 ; c ; <base64> BEL`) written to the pane's terminal. herdr passes a pane's OSC 52 on to the client's
//! terminal, which puts the text on the user's own clipboard (herdr 0.9.5: its client writes the sequence to its
//! terminal when it prefers OSC 52, as over SSH, or when no clipboard tool of the machine took the text).
use crate::base::platform::{CopyHandler, Tty};
use base64::Engine;
use std::sync::Arc;

/// The most base64 one copy may carry: outer terminals drop a larger OSC 52 silently (xterm's and tmux's limits sit
/// near 100 KB), and peek would report a copy that never arrived.
pub const MAX_BASE64: usize = 100_000;

pub struct Osc52Clipboard {
    tty: Arc<dyn Tty + Send + Sync>,
}

impl Osc52Clipboard {
    /// Copies through `tty`, the viewer's pane.
    pub fn new(tty: Arc<dyn Tty + Send + Sync>) -> Osc52Clipboard {
        Osc52Clipboard { tty }
    }
}

impl CopyHandler<str> for Osc52Clipboard {
    /// The text as UTF-8 in base64, in one write. Whether the outer terminal honours OSC 52 cannot be seen from here,
    /// so a written sequence is a copy made; one over `MAX_BASE64` is refused instead.
    fn copy(&self, text: &str) -> Result<(), String> {
        let b64 = base64::engine::general_purpose::STANDARD.encode(text);
        if b64.len() > MAX_BASE64 {
            return Err("too large for OSC 52".into());
        }
        self.tty.write(&format!("\x1b]52;c;{b64}\x07"));
        Ok(())
    }
}
