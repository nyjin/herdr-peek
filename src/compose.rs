//! The composition module (spec "The mapping"): the one place that knows the OS and the access, and so the one place
//! that picks which adapter serves each platform trait, or none. `choose` is the table, pure; `viewer` and `watch`
//! put the chosen adapters together. Features hold what this module gave them and never ask which column they are in.
use crate::base::access::{detect, Access, EnvFacts, Os};
use std::io;
use std::path::Path;

/// What renders pages: `base::platform::WebView` and its `MainLoop`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    /// WKWebView on the main dispatch queue (`mac/`).
    WebKit,
    /// Headless Chrome over CDP, on the portable loop.
    Cdp,
}

/// What gives the system values (`base::platform::System`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemKind {
    /// AppKit.
    Mac,
    /// The Linux desktop's settings.
    Desktop,
    /// Windows' settings, from WSL.
    Windows,
    /// The defaults: no desktop to ask.
    Plain,
}

/// A clipboard implementation, for watching (select to open) or copying.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipKind {
    /// The macOS pasteboard.
    Pasteboard,
    /// The X11 or Wayland clipboard.
    Desktop,
    /// The Windows clipboard, from WSL.
    Windows,
    /// OSC 52 through the pane's terminal: text copying only.
    Osc52,
}

/// What opens a link in a browser (`base::platform::Opener`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenerKind {
    /// A command line, the target added as one more argument: `open`, `xdg-open`, or `$PEEK_OPEN`'s words.
    Command(Vec<String>),
    /// `wslview`, else `explorer.exe`.
    Wsl,
    /// No browser to reach: the address in a herdr notification.
    Notify,
}

/// The implementation each trait gets in one `(Os, Access)` column; `None` where the column has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub engine: Engine,
    pub system: SystemKind,
    pub watcher: Option<ClipKind>,
    pub copy_text: Option<ClipKind>,
    pub copy_image: Option<ClipKind>,
    pub opener: OpenerKind,
}

/// The environment's facts, read from the variables and the marker files.
pub fn env_facts() -> EnvFacts {
    let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    EnvFacts {
        wsl_distro: set("WSL_DISTRO_NAME"),
        wsl_interop: set("WSL_INTEROP"),
        run_wsl: Path::new("/run/WSL").exists(),
        binfmt_wsl: Path::new("/proc/sys/fs/binfmt_misc/WSLInterop").exists(),
        kernel_release: std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim().to_string(),
        ssh: set("SSH_CONNECTION") || set("SSH_TTY"),
        display: set("DISPLAY") || set("WAYLAND_DISPLAY"),
        forced: std::env::var("PEEK_ACCESS").ok(),
    }
}

/// This process's OS and access, from its own environment.
pub fn current() -> (Os, Access) {
    let os = if cfg!(target_os = "macos") { Os::Mac } else { Os::Linux };
    (os, detect(os, &env_facts()))
}

/// The table: which implementation each trait gets for `os` and `access`. `peek_open` (`$PEEK_OPEN`) replaces the
/// column's opener in every column when it holds a command. The OS decides the engine and the system values; the
/// access decides the clipboard and the opener. A Mac told it is over SSH or at a console (`PEEK_ACCESS`) keeps
/// WebKit and AppKit and takes that column's clipboard and opener; WSL means nothing on a Mac, so there it is the
/// Mac's own column.
pub fn choose(os: Os, access: Access, peek_open: Option<&str>) -> Choice {
    let command = |words: &[&str]| OpenerKind::Command(words.iter().map(|w| w.to_string()).collect());
    let every = |clip: ClipKind| (Some(clip), Some(clip), Some(clip));
    let (engine, system, (watcher, copy_text, copy_image), opener) = match (os, access) {
        (Os::Mac, Access::Local | Access::Wsl) => {
            (Engine::WebKit, SystemKind::Mac, every(ClipKind::Pasteboard), command(&["open"]))
        }
        (Os::Linux, Access::Local) => {
            (Engine::Cdp, SystemKind::Desktop, every(ClipKind::Desktop), command(&["xdg-open"]))
        }
        (Os::Linux, Access::Wsl) => (Engine::Cdp, SystemKind::Windows, every(ClipKind::Windows), OpenerKind::Wsl),
        (_, Access::Ssh | Access::Console) => {
            let (engine, system) = match os {
                Os::Mac => (Engine::WebKit, SystemKind::Mac),
                Os::Linux => (Engine::Cdp, SystemKind::Plain),
            };
            (engine, system, (None, Some(ClipKind::Osc52), None), OpenerKind::Notify)
        }
    };
    let opener = match peek_open {
        Some(v) if !v.trim().is_empty() => OpenerKind::Command(v.split_whitespace().map(String::from).collect()),
        _ => opener,
    };
    Choice { engine, system, watcher, copy_text, copy_image, opener }
}

/// The viewer pane for the Claude pane in `PEEK_SOURCE`; with a file, that file is shown directly. The macOS
/// platform, with the Unix terminal and shared memory, and the portable file watch and opener.
#[cfg(target_os = "macos")]
pub fn viewer(path: Option<&Path>) -> io::Result<()> {
    use crate::mac::clipboard::Pasteboard;
    use crate::portable::{opener::CommandOpener, watch::NotifyWatch};
    use crate::unix::{shm::ShmTransport, tty::UnixTty};
    use std::{rc::Rc, sync::Arc};
    let tty = Arc::new(UnixTty::new(&crate::base::ansi::leave()));
    let opener = Arc::new(CommandOpener::from_env());
    // one pasteboard, handed over as both copies
    let clip = Rc::new(Pasteboard);
    let (copy_text, copy_image) = (Some(clip.clone() as _), Some(clip as _));
    let (images, watch) = (Rc::new(ShmTransport::new()), Rc::new(NotifyWatch));
    let p = crate::mac::platform(tty, images, watch, opener, copy_text, copy_image);
    crate::driver::run(p, &std::env::var("PEEK_SOURCE").unwrap_or_default(), path)
}

#[cfg(not(target_os = "macos"))]
pub fn viewer(_path: Option<&Path>) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "the viewer needs macOS"))
}

/// The select-to-open watcher, on the clipboard this environment watches.
#[cfg(target_os = "macos")]
pub fn watch() -> io::Result<()> {
    crate::cli::watch::run(&crate::mac::clipboard::Pasteboard, crate::cli::link::run_select)
}

#[cfg(not(target_os = "macos"))]
pub fn watch() -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "the clipboard watcher needs macOS"))
}

/// Whether select to open has a watcher here: the column has a clipboard to watch, and `watch` can run it (only
/// on macOS so far).
pub fn watcher_available() -> bool {
    let (os, access) = current();
    cfg!(target_os = "macos") && choose(os, access, None).watcher.is_some()
}
