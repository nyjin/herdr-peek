//! The composition module (spec "The mapping"): the one place that knows the OS and the access, and so the one place
//! that picks which adapter serves each platform trait, or none. `choose` is the table, pure; `viewer` and `watch`
//! put the chosen adapters together. Features hold what this module gave them and never ask which column they are in.
//! `chrome` chooses the Linux viewer's Chrome, draws its download and shows why there is none.
mod chrome;

pub use chrome::{
    chrome_cache, chrome_command, chrome_failure, ensure_chrome, failure_text, launch_first, missing_libraries_help,
    missing_libraries_help_for, start_chrome, start_chrome_from, t64_names, update_chrome_in_background,
    Skips, StartedChrome, CHROME_FEED,
};

use crate::base::access::{detect, Access, EnvFacts, Os};
use crate::base::platform::Opener;
use crate::portable::opener::CommandOpener;
use crate::services::herdr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

/// The opener this process's column gets (`$PEEK_OPEN` first).
pub fn opener() -> Arc<dyn Opener + Send + Sync> {
    let (os, access) = current();
    match choose(os, access, std::env::var("PEEK_OPEN").ok().as_deref()).opener {
        OpenerKind::Command(words) => Arc::new(CommandOpener::new(words)),
        // until the WSL opener (`wslview`, else `explorer.exe`) comes, what `peek link` ran there before: `xdg-open`
        OpenerKind::Wsl => Arc::new(CommandOpener::new(vec!["xdg-open".into()])),
        OpenerKind::Notify => Arc::new(NotifyOpener),
    }
}

/// The opener where no browser can be reached (SSH, a console): the address in a herdr notification, so the user can
/// open it on their own machine. A notification herdr did not show is an error.
pub struct NotifyOpener;

impl Opener for NotifyOpener {
    fn open(&self, target: &str) -> io::Result<()> {
        herdr::try_notify(&format!("Open on your machine: {target}"))
    }
}

/// The folder holding Claude Code's per-project temp folders for user `uid`: `claude-<uid>` under
/// `claude_tmpdir` (`$CLAUDE_CODE_TMPDIR`, as `claude_tmpdir` gives it) when it is set and not empty, else under
/// `/tmp`, on macOS by its real path `/private/tmp`. Pure: it reads nothing.
///
/// That is Claude Code's own rule, read from its build (2.1.332, its bundled JavaScript): the per-uid root is
/// `path.join(Dp(), "claude-" + process.getuid())`, where `Dp()` returns `$CLAUDE_CODE_TMPDIR` when it is truthy
/// (so an empty value counts as unset) and `"/tmp"` otherwise.
pub fn claude_tmp_root(os: Os, uid: u32, claude_tmpdir: Option<&Path>) -> PathBuf {
    let folder = format!("claude-{uid}");
    match (claude_tmpdir.filter(|d| !d.as_os_str().is_empty()), os) {
        (Some(dir), _) => dir.join(folder),
        (None, Os::Mac) => Path::new("/private/tmp").join(folder),
        (None, Os::Linux) => Path::new("/tmp").join(folder),
    }
}

/// A `$CLAUDE_CODE_TMPDIR` value as the folder to use: by its real path, as the default's is, when it exists; as
/// given otherwise; `None` when unset or empty.
pub fn claude_tmpdir(value: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let dir = Path::new(value.filter(|v| !v.is_empty())?);
    Some(std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()))
}

/// This process's `claude_tmp_root`, with its `$CLAUDE_CODE_TMPDIR`.
pub fn tmp_root() -> PathBuf {
    // SAFETY: getuid(2) cannot fail and touches no memory.
    let uid = unsafe { libc::getuid() };
    let dir = claude_tmpdir(std::env::var_os("CLAUDE_CODE_TMPDIR").as_deref());
    claude_tmp_root(current().0, uid, dir.as_deref())
}

/// The viewer pane for the Claude pane in `PEEK_SOURCE`; with a file, that file is shown directly. The macOS
/// platform, with the Unix terminal and shared memory, the portable file watch, the column's opener and the
/// pasteboard.
#[cfg(target_os = "macos")]
pub fn viewer(path: Option<&Path>) -> io::Result<()> {
    use crate::mac::clipboard::Pasteboard;
    use crate::portable::watch::NotifyWatch;
    use crate::unix::{shm::ShmTransport, tty::UnixTty};
    use std::rc::Rc;
    let tty = Arc::new(UnixTty::new(&crate::base::ansi::leave()));
    // one pasteboard, handed over as both copies
    let clip = Rc::new(Pasteboard);
    let (copy_text, copy_image) = (Some(clip.clone() as _), Some(clip as _));
    let (images, watch) = (Rc::new(ShmTransport::new()), Rc::new(NotifyWatch));
    let p = crate::mac::platform(tty, images, watch, opener(), copy_text, copy_image);
    crate::driver::run(p, &std::env::var("PEEK_SOURCE").unwrap_or_default(), path)
}

#[cfg(not(target_os = "macos"))]
pub fn viewer(_path: Option<&Path>) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "the viewer needs macOS"))
}

/// The select-to-open watcher, on the clipboard this environment watches.
#[cfg(target_os = "macos")]
pub fn watch() -> io::Result<()> {
    let tmp_root = tmp_root();
    crate::cli::watch::run(&crate::mac::clipboard::Pasteboard, |text| crate::cli::link::run_select(text, &tmp_root))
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
