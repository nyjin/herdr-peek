//! The viewer and the watcher put together from the table (`choose`), on every OS: for each trait the adapter its
//! column names, or none. A chosen adapter that cannot be built here (no display for the X11 or Wayland clipboard,
//! no `powershell.exe`) is absent as well, with why in the viewer's log: copies are then "not available", the
//! Windows settings fall back to the plain defaults, and the watcher does not run.
//!
//! The Linux viewer (`Engine::Cdp`): Chrome started (the download drawn in the pane, or the failure screen) before
//! the driver takes the terminal; then the platform, and `driver::run`. What happened before the log was open, and
//! the background update of peek's own Chrome, follow once the driver runs.
use super::{choose, chrome_failure, current, opener, start_chrome, tmp_root, update_chrome_in_background};
use super::{Choice, ClipKind, Engine, SystemKind};
use crate::base::platform::{ClipboardWatcher, CopyHandler, MainLoop, Platform, Png, System, Tty};
use crate::driver;
use crate::services::state;
use crate::unix::osc52::Osc52Clipboard;
use crate::wsl::clipboard::WinClipboard;
use crate::wsl::host::{powershell, Host};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long the viewer's PowerShell host may take per request: its copies run on the main thread. The watcher's host
/// keeps the host's own 10 s; a fresh process's first reply has 10 s in both (`wsl::host`).
const VIEWER_HOST_TIMEOUT: Duration = Duration::from_secs(3);

/// peek's copy mark (`base::copy_mark`), shared by the viewer, which copies, and the watcher, which watches.
pub fn mark_file() -> PathBuf {
    state::state_dir().join("copy-mark")
}

/// Whether select to open has a watcher here: the column names a clipboard to watch.
pub fn watcher_available() -> bool {
    let (os, access) = current();
    choose(os, access, None).watcher.is_some()
}

/// The select-to-open watcher, on the clipboard the column watches; an error when the column has none. The clipboard
/// is built by `cli::watch::run` once it holds the server's lock; one that cannot be built is logged there.
pub fn watch() -> io::Result<()> {
    let not_here = |why: String| format!("select to open is not available here: {why}");
    let (os, access) = current();
    let kind = choose(os, access, None).watcher;
    if kind.is_none() {
        let why = not_here(watcher(None).err().unwrap_or_default());
        crate::cli::watch::unavailable(&why);
        return Err(io::Error::new(io::ErrorKind::Unsupported, why));
    }
    let tmp_root = tmp_root();
    crate::cli::watch::run(|| watcher(kind).map_err(not_here), |text| crate::cli::link::run_select(text, &tmp_root))
}

fn watcher(kind: Option<ClipKind>) -> Result<Box<dyn ClipboardWatcher>, String> {
    match kind {
        None => Err("no clipboard of this machine is the user's".into()),
        Some(ClipKind::Pasteboard) => pasteboard_watcher(),
        Some(ClipKind::Desktop) => desktop_watcher(),
        Some(ClipKind::Windows) => {
            let host = Hosts::new(None).get()?;
            Ok(Box::new(WinClipboard::new(host, mark_file())))
        }
        Some(ClipKind::Osc52) => Err("OSC 52 cannot be watched".into()),
    }
}

#[cfg(target_os = "macos")]
fn pasteboard_watcher() -> Result<Box<dyn ClipboardWatcher>, String> {
    Ok(Box::new(crate::mac::clipboard::Pasteboard))
}

#[cfg(not(target_os = "macos"))]
fn pasteboard_watcher() -> Result<Box<dyn ClipboardWatcher>, String> {
    Err("the pasteboard is macOS's".into())
}

/// Wayland's data-control when `WAYLAND_DISPLAY` is set and the compositor has it, else X11 (XWayland too), both
/// learning of copies from events; or both reasons.
#[cfg(target_os = "linux")]
fn desktop_watcher() -> Result<Box<dyn ClipboardWatcher>, String> {
    use crate::linux::{wayland_watch::wayland_watcher, x11_watch::x11_watcher};
    let wayland = match wayland_watcher(mark_file()) {
        Ok(watcher) => return Ok(Box::new(watcher)),
        Err(why) => why,
    };
    match x11_watcher(mark_file()) {
        Ok(watcher) => Ok(Box::new(watcher)),
        Err(x11) => Err(format!("{wayland}; {x11}")),
    }
}

#[cfg(not(target_os = "linux"))]
fn desktop_watcher() -> Result<Box<dyn ClipboardWatcher>, String> {
    Err("the X11 and Wayland clipboard is Linux's".into())
}

/// The PowerShell host, started on first use, once: a column without Windows starts none.
struct Hosts {
    timeout: Option<Duration>,
    host: Option<Result<Arc<Mutex<Host>>, String>>,
}

impl Hosts {
    fn new(timeout: Option<Duration>) -> Hosts {
        Hosts { timeout, host: None }
    }

    /// `$PEEK_WSL_POWERSHELL` (a stand-in), else `powershell.exe`, running peek's host script.
    fn get(&mut self) -> Result<Arc<Mutex<Host>>, String> {
        let timeout = self.timeout;
        self.host
            .get_or_insert_with(|| {
                let program = std::env::var_os("PEEK_WSL_POWERSHELL")
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| OsString::from("powershell.exe"));
                let mut host =
                    Host::start(powershell(&program)).map_err(|e| format!("{}: {e}", program.to_string_lossy()))?;
                if let Some(t) = timeout {
                    host.set_timeout(t);
                }
                Ok(Arc::new(Mutex::new(host)))
            })
            .clone()
    }
}

/// The viewer's two copies.
#[derive(Default)]
struct Copies {
    text: Option<Rc<dyn CopyHandler<str>>>,
    image: Option<Rc<dyn CopyHandler<Png>>>,
}

impl Copies {
    /// One clipboard handed over as both copies.
    fn both<C: CopyHandler<str> + CopyHandler<Png> + 'static>(clip: C) -> Copies {
        let clip = Rc::new(clip);
        Copies { text: Some(clip.clone()), image: Some(clip) }
    }
}

/// The copies the column names: each clipboard built once, whatever copies it serves.
fn copies(choice: &Choice, tty: &Arc<dyn Tty + Send + Sync>, hosts: &mut Hosts, notes: &mut Vec<String>) -> Copies {
    let mut built: Vec<(ClipKind, Copies)> = Vec::new();
    for kind in [choice.copy_text, choice.copy_image].into_iter().flatten() {
        if !built.iter().any(|(k, _)| *k == kind) {
            built.push((kind, copy_handlers(kind, tty, hosts, notes)));
        }
    }
    let of = |kind: Option<ClipKind>| built.iter().find(|(k, _)| Some(*k) == kind).map(|(_, c)| c);
    Copies {
        text: of(choice.copy_text).and_then(|c| c.text.clone()),
        image: of(choice.copy_image).and_then(|c| c.image.clone()),
    }
}

fn copy_handlers(
    kind: ClipKind,
    tty: &Arc<dyn Tty + Send + Sync>,
    hosts: &mut Hosts,
    notes: &mut Vec<String>,
) -> Copies {
    match kind {
        ClipKind::Pasteboard => pasteboard_copies(),
        ClipKind::Desktop => desktop_copies(notes),
        ClipKind::Windows => match hosts.get() {
            Ok(host) => Copies::both(WinClipboard::new(host, mark_file())),
            Err(why) => {
                notes.push(format!("clipboard: the Windows clipboard cannot be reached: {why}"));
                Copies::default()
            }
        },
        ClipKind::Osc52 => Copies { text: Some(Rc::new(Osc52Clipboard::new(tty.clone()))), image: None },
    }
}

#[cfg(target_os = "macos")]
fn pasteboard_copies() -> Copies {
    Copies::both(crate::mac::clipboard::Pasteboard)
}

#[cfg(not(target_os = "macos"))]
fn pasteboard_copies() -> Copies {
    Copies::default()
}

/// The X11 or Wayland clipboard, let go of as the viewer quits so a clipboard manager can keep the last copy.
#[cfg(target_os = "linux")]
fn desktop_copies(notes: &mut Vec<String>) -> Copies {
    use crate::linux::clipboard::{DesktopClipboard, SystemBackend};
    match SystemBackend::new() {
        Ok(backend) => {
            let clip = Rc::new(DesktopClipboard::new(Box::new(backend), mark_file()));
            let release = clip.clone();
            driver::before_exit(Box::new(move || release.release()));
            Copies { text: Some(clip.clone()), image: Some(clip) }
        }
        Err(why) => {
            notes.push(format!("clipboard: none: {why}"));
            Copies::default()
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn desktop_copies(_notes: &mut Vec<String>) -> Copies {
    Copies::default()
}

/// The system values the column names, for the CDP engine (WebKit's are AppKit's, `mac::platform`).
fn system(kind: SystemKind, hosts: &mut Hosts, notes: &mut Vec<String>) -> Rc<dyn System> {
    use crate::portable::system::PlainSystem;
    match kind {
        SystemKind::Desktop => {
            Rc::new(crate::linux::system::DesktopSystem::new(Box::new(crate::linux::system::run_command)))
        }
        SystemKind::Windows => match hosts.get() {
            Ok(host) => Rc::new(crate::wsl::system::WinSystem::new(host)),
            Err(why) => {
                notes.push(format!("system: Windows' settings cannot be read: {why}"));
                Rc::new(PlainSystem)
            }
        },
        SystemKind::Plain | SystemKind::Mac => Rc::new(PlainSystem),
    }
}

/// The viewer pane for the Claude pane in `PEEK_SOURCE`; with a file, that file is shown directly.
pub fn viewer(path: Option<&Path>) -> io::Result<()> {
    let (os, access) = current();
    let choice = choose(os, access, std::env::var("PEEK_OPEN").ok().as_deref());
    let tty: Arc<dyn Tty + Send + Sync> = Arc::new(crate::unix::tty::UnixTty::new(&crate::base::ansi::leave()));
    let source = std::env::var("PEEK_SOURCE").unwrap_or_default();
    match choice.engine {
        Engine::WebKit => webkit_viewer(&choice, tty, &source, path),
        Engine::Cdp => cdp_viewer(&choice, tty, &source, path),
    }
}

/// Lines for the viewer log from before it was open, written once the driver runs.
fn post_notes(main: &dyn MainLoop, notes: Vec<String>) {
    main.post(Box::new(move || notes.iter().for_each(|n| driver::note(n))));
}

/// The macOS platform: WebKit and AppKit, the Unix terminal and shared memory, the portable file watch, and the
/// column's opener and copies.
#[cfg(target_os = "macos")]
fn webkit_viewer(choice: &Choice, tty: Arc<dyn Tty + Send + Sync>, source: &str, path: Option<&Path>) -> io::Result<()> {
    let mut notes = Vec::new();
    let copies = copies(choice, &tty, &mut Hosts::new(Some(VIEWER_HOST_TIMEOUT)), &mut notes);
    let images = Rc::new(crate::unix::shm::ShmTransport::new());
    let watch = Rc::new(crate::portable::watch::NotifyWatch);
    let p = crate::mac::platform(tty, images, watch, opener(), copies.text, copies.image);
    post_notes(&*p.main, notes);
    driver::run(p, source, path)
}

#[cfg(not(target_os = "macos"))]
fn webkit_viewer(_: &Choice, _: Arc<dyn Tty + Send + Sync>, _: &str, _: Option<&Path>) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "WebKit is macOS's"))
}

/// The CDP platform: Chrome on the portable loop, the column's system values, copies and opener.
fn cdp_viewer(choice: &Choice, tty: Arc<dyn Tty + Send + Sync>, source: &str, path: Option<&Path>) -> io::Result<()> {
    use crate::portable::main_loop::ChannelLoop;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let profile = profile_dir(runtime.as_deref(), std::process::id());
    if let Some(parent) = profile.parent() {
        remove_stale_profiles(parent);
    }
    // SAFETY: getuid(2) cannot fail and touches no memory.
    crate::base::fsutil::private_dir(&profile, unsafe { libc::getuid() })?;
    let main = Rc::new(ChannelLoop::new());
    let poster = main.poster();
    let mut notes = Vec::new();
    let started = match start_chrome(&profile, poster.clone(), &mut |line| notes.push(line)) {
        Ok(started) => started,
        Err(e) => {
            chrome_failure(&e);
            return Err(e);
        }
    };
    let sandbox = if started.launched.sandboxed { "with its sandbox" } else { "without its sandbox" };
    notes.push(format!("chrome: {} (from {}), {sandbox}", started.chrome.display(), started.source.describe()));
    // the cached version in use is kept from pruning while the viewer runs
    let hold = started.hold;
    let images = Rc::new(crate::unix::shm::ShmTransport::new());
    let web = crate::cdp::webview::CdpWebView::new(started.launched, images.clone(), Box::new(|l| driver::note(&l)));
    let mut hosts = Hosts::new(Some(VIEWER_HOST_TIMEOUT));
    let system = system(choice.system, &mut hosts, &mut notes);
    let copies = copies(choice, &tty, &mut hosts, &mut notes);
    let p = Platform {
        web: Rc::new(web),
        main: main.clone(),
        system,
        watch: Rc::new(crate::portable::watch::NotifyWatch),
        opener: opener(),
        tty,
        images,
        copy_text: copies.text,
        copy_image: copies.image,
    };
    post_notes(&*main, notes);
    // once the driver has the terminal: the check for a newer chrome-headless-shell, which shows nothing
    let post = poster.clone();
    poster(Box::new(move || {
        update_chrome_in_background(move |line| post(Box::new(move || driver::note(&line))));
    }));
    let result = driver::run(p, source, path);
    drop(hold);
    result
}

/// The viewer's Chrome profile folder: `peek-chrome-<pid>` under `$XDG_RUNTIME_DIR` when set and not empty, else
/// under `/tmp`.
pub fn profile_dir(runtime_dir: Option<&Path>, pid: u32) -> PathBuf {
    let parent = runtime_dir.filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("/tmp"));
    parent.join(format!("peek-chrome-{pid}"))
}

/// Remove the `peek-chrome-<pid>` folders in `dir` whose viewer has ended: the viewer quits by `process::exit`, so it
/// never removes its own. A pid that names a running process (or one of another user's, which `kill` may not
/// signal) is kept; other names (`peek chrome`'s `peek-chrome-probe-<pid>`) are not a viewer's.
pub fn remove_stale_profiles(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()) {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.strip_prefix("peek-chrome-")) else { continue };
        if pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(pid) = pid.parse::<i32>() else { continue };
        if pid > 0 && !alive(pid) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether process `pid` exists: `kill(pid, 0)` succeeds, or is refused (another user's).
fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 checks the process without signalling it.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return true;
    }
    io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}
