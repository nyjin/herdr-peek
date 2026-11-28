//! The command opener (decision 4): a command line with the target appended, as the composition module chose it:
//! `open` on macOS, `xdg-open` on a Linux desktop, or `$PEEK_OPEN`'s words in every column.
use crate::base::platform::Opener;
use std::io;
use std::process::Command;

pub struct CommandOpener {
    /// The command and its arguments.
    words: Vec<String>,
}

impl CommandOpener {
    /// With `words` as the command line before the target. Empty `words` open nothing (an error at `open`).
    pub fn new(words: Vec<String>) -> CommandOpener {
        CommandOpener { words }
    }

    /// The command line that opens `target`: the words, and the target as one more argument.
    pub fn argv(&self, target: &str) -> Vec<String> {
        let mut words = self.words.clone();
        words.push(target.into());
        words
    }
}

impl Opener for CommandOpener {
    /// Runs the command and waits; a command that exits with a failure is an error naming it and its status.
    fn open(&self, target: &str) -> io::Result<()> {
        if self.words.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the opener has no command"));
        }
        let words = self.argv(target);
        let status = Command::new(&words[0]).args(&words[1..]).status()?;
        if !status.success() {
            return Err(io::Error::other(format!("{} failed: {status}", words[0])));
        }
        Ok(())
    }
}
