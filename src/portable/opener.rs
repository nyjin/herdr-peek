//! The opener (decision 4): `$PEEK_OPEN` when set, else `open` on macOS and `xdg-open` elsewhere. Under WSL2
//! `$PEEK_OPEN` names `wslview` or `explorer.exe`.
use crate::base::platform::Opener;
use std::io;
use std::process::Command;

pub struct CommandOpener {
    /// `$PEEK_OPEN`'s value, read once when the opener is made.
    peek_open: Option<String>,
}

impl CommandOpener {
    pub fn from_env() -> CommandOpener {
        CommandOpener::new(std::env::var("PEEK_OPEN").ok())
    }

    /// With `peek_open` as `$PEEK_OPEN` (tests pass it here rather than set the variable).
    pub fn new(peek_open: Option<String>) -> CommandOpener {
        CommandOpener { peek_open }
    }

    /// The command line that opens `target`: `$PEEK_OPEN` split on whitespace, else the system's opener, and the
    /// target as one more argument.
    pub fn argv(&self, target: &str) -> Vec<String> {
        let mut words: Vec<String> = match &self.peek_open {
            Some(v) if !v.trim().is_empty() => v.split_whitespace().map(String::from).collect(),
            _ => vec![if cfg!(target_os = "macos") { "open" } else { "xdg-open" }.into()],
        };
        words.push(target.into());
        words
    }
}

impl Opener for CommandOpener {
    fn open(&self, target: &str) -> io::Result<()> {
        let words = self.argv(target);
        Command::new(&words[0]).args(&words[1..]).status().map(|_| ())
    }
}
