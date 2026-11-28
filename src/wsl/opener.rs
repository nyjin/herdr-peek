//! The Windows browser or default app from WSL: `wslview` (wslu) when it is installed, else `explorer.exe`. A file
//! target is an absolute WSL path: `wslview` takes it as it is and translates it itself, and for `explorer.exe` it
//! is named for Windows first (`wslpath -w`). Web and `mailto:` addresses go as they are.
use super::{windows_path, wslpath};
use crate::base::platform::Opener;
use std::io;
use std::path::PathBuf;
use std::process::Command;

/// How a command's exit status tells a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Exit {
    /// Anything but 0 is a failure (`wslview`).
    Plain,
    /// 0 and 1 are success: `explorer.exe` exits 1 when it hands the target to the running Explorer, the usual case,
    /// so only another status is a failure. (Widely reported; checked on Windows by hand, Task 14's checklist.)
    Explorer,
}

pub struct WslOpener {
    /// The command and its arguments before the target.
    command: Vec<String>,
    exit: Exit,
    /// The `wslpath` command, for `explorer.exe`'s file targets.
    wslpath: Vec<String>,
}

impl WslOpener {
    /// Opens with `command` (`wslview`), whose status says whether it opened.
    pub fn wslview(command: Vec<String>) -> WslOpener {
        WslOpener { command, exit: Exit::Plain, wslpath: Vec::new() }
    }

    /// Opens with `command` (`explorer.exe`), which exits 1 on success, naming file targets with `wslpath`.
    pub fn explorer(command: Vec<String>, wslpath: Vec<String>) -> WslOpener {
        WslOpener { command, exit: Exit::Explorer, wslpath }
    }

    /// `wslview` when a folder of `path` (the `PATH` the composition root read) has it, else `explorer.exe`.
    pub fn choose(path: &[PathBuf]) -> WslOpener {
        match path.iter().map(|dir| dir.join("wslview")).find(|p| p.is_file()) {
            Some(wslview) => WslOpener::wslview(vec![wslview.display().to_string()]),
            None => WslOpener::explorer(vec!["explorer.exe".to_string()], wslpath()),
        }
    }

    /// The command line before the target.
    pub fn command(&self) -> &[String] {
        &self.command
    }
}

impl Opener for WslOpener {
    /// Runs the command and waits; a failure is an error naming the command and its status.
    fn open(&self, target: &str) -> io::Result<()> {
        let Some((program, words)) = self.command.split_first() else {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the opener has no command"));
        };
        let target = match self.exit == Exit::Explorer && target.starts_with('/') {
            true => windows_path(&self.wslpath, target.as_ref()).map_err(io::Error::other)?,
            false => target.to_string(),
        };
        let status = Command::new(program).args(words).arg(&target).status()?;
        let ok = match self.exit {
            Exit::Plain => status.success(),
            Exit::Explorer => matches!(status.code(), Some(0 | 1)),
        };
        if !ok {
            return Err(io::Error::other(format!("{program} failed: {status}")));
        }
        Ok(())
    }
}
