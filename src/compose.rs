//! The composition module (spec "The mapping"): the one place that knows the OS and the access, and so the one place
//! that picks which adapter serves each platform trait, or none. `choose` is the table, pure; `viewer` and `watch`
//! put the chosen adapters together. Features hold what this module gave them and never ask which column they are in.
use crate::base::access::{detect, Access, EnvFacts, Os};
use crate::base::platform::{Opener, Poster};
use crate::cdp::chrome::{self, LocateEnv, Progress, Source};
use crate::cdp::launch::{launch_within, Launched};
use crate::portable::opener::CommandOpener;
use crate::services::herdr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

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

/// Chrome for Testing's feed of the latest versions, which names every download; `$PEEK_CHROME_FEED` replaces it
/// (tests).
pub const CHROME_FEED: &str =
    "https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions-with-downloads.json";

/// How long each found browser may take to answer before the next is tried.
const CHROME_ANSWER_WITHIN: Duration = Duration::from_secs(30);

/// The cache of peek's own `chrome-headless-shell`: `$XDG_CACHE_HOME/peek/chrome` when that is set and not empty,
/// else `~/.cache/peek/chrome`.
pub fn chrome_cache(xdg_cache_home: Option<&Path>, home: &Path) -> PathBuf {
    match xdg_cache_home.filter(|d| !d.as_os_str().is_empty()) {
        Some(dir) => dir.join("peek/chrome"),
        None => home.join(".cache/peek/chrome"),
    }
}

/// Where this process looks for a Chrome.
fn locate_env() -> LocateEnv {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let home = PathBuf::from(var("HOME").unwrap_or_default());
    LocateEnv {
        peek_chrome: var("PEEK_CHROME").map(PathBuf::from),
        path: std::env::split_paths(&var("PATH").unwrap_or_default()).collect(),
        cache: chrome_cache(var("XDG_CACHE_HOME").map(PathBuf::from).as_deref(), &home),
    }
}

fn chrome_feed() -> String {
    std::env::var("PEEK_CHROME_FEED").ok().filter(|f| !f.is_empty()).unwrap_or_else(|| CHROME_FEED.to_string())
}

/// The browsers to try, in the locator's order. On macOS the installed Chrome and Brave apps come after `PATH`
/// (`peek chrome` there; the macOS viewer itself uses WebKit).
fn chrome_candidates(env: &LocateEnv) -> Vec<(PathBuf, Source)> {
    let mut found = chrome::candidates(env);
    if cfg!(target_os = "macos") {
        let at = found.iter().position(|(_, s)| *s == Source::Cache).unwrap_or(found.len());
        let apps = [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        ];
        let apps = apps.iter().map(PathBuf::from).filter(|p| p.is_file()).map(|p| (p, Source::App));
        found.splice(at..at, apps);
    }
    found
}

/// The first of `candidates` that starts and answers within `answer_within`, and which it was. One that fails or
/// does not answer is skipped, with its reason logged, and the next is tried; what a failed attempt left in
/// `profile` (a folder for Chrome's profile alone) is emptied first.
pub fn launch_first(
    candidates: &[PathBuf],
    profile: &Path,
    poster: Poster,
    answer_within: Duration,
    log: &mut dyn FnMut(String),
) -> Option<(Launched, PathBuf)> {
    for (n, chrome) in candidates.iter().enumerate() {
        if n > 0 {
            empty(profile);
        }
        match launch_within(chrome, profile, poster.clone(), answer_within) {
            Ok(started) => return Some((started, chrome.clone())),
            Err(e) => log(format!("chrome: skipped {}: {e}", chrome.display())),
        }
    }
    None
}

/// The folder `dir` emptied, the folder itself kept.
fn empty(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()) {
        let path = entry.path();
        let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
    }
}

/// A running Chrome for the viewer, and where it came from.
pub struct StartedChrome {
    pub launched: Launched,
    pub chrome: PathBuf,
    pub source: Source,
    /// The cached version in use, kept from pruning while this is held (`None` for a browser on `PATH`).
    pub hold: Option<std::fs::File>,
}

/// A running Chrome for the viewer: the found browsers in order, one that fails skipped (`launch_first`); peek's own
/// `chrome-headless-shell` last, downloaded with progress when the cache has none. A failure is an error saying why
/// (its missing libraries in it: `chrome::missing_in`); showing it is the caller's (`chrome_failure`).
pub fn start_chrome(profile: &Path, poster: Poster, log: &mut dyn FnMut(String)) -> io::Result<StartedChrome> {
    let env = locate_env();
    start_chrome_from(&chrome_candidates(&env), &env.cache, &chrome_feed(), profile, poster, CHROME_ANSWER_WITHIN, log)
}

/// `start_chrome` with its candidates, cache, feed and bound given (tests).
pub fn start_chrome_from(
    candidates: &[(PathBuf, Source)],
    cache: &Path,
    feed: &str,
    profile: &Path,
    poster: Poster,
    answer_within: Duration,
    log: &mut dyn FnMut(String),
) -> io::Result<StartedChrome> {
    let paths: Vec<PathBuf> = candidates.iter().map(|(p, _)| p.clone()).collect();
    let started = |launched, chrome: PathBuf, source| {
        let hold = chrome::hold(cache, &chrome);
        StartedChrome { launched, chrome, source, hold }
    };
    if let Some((launched, chrome)) = launch_first(&paths, profile, poster.clone(), answer_within, log) {
        let source = candidates.iter().find(|(p, _)| *p == chrome).map_or(Source::Path, |(_, s)| *s);
        return Ok(started(launched, chrome, source));
    }
    // the cached shell was tried and failed: another download would be the same one
    if let Some((shell, _)) = candidates.iter().find(|(_, s)| *s == Source::Cache) {
        return Err(cannot_start(shell));
    }
    let shell = download_chrome(cache, feed)?;
    empty(profile);
    match launch_within(&shell, profile, poster, answer_within) {
        Ok(launched) => Ok(started(launched, shell, Source::Cache)),
        Err(e) => {
            log(format!("chrome: {} did not start: {e}", shell.display()));
            Err(cannot_start(&shell))
        }
    }
}

/// Why `shell` cannot start: its missing libraries when `ldd` names some.
fn cannot_start(shell: &Path) -> io::Error {
    let missing = chrome::missing_for(shell);
    if missing.is_empty() {
        io::Error::other(format!("{} did not start", shell.display()))
    } else {
        io::Error::other(chrome::MissingLibraries(missing))
    }
}

/// The failure screen before the driver starts: why there is no Chrome, what to do, and a key to close.
pub fn chrome_failure(e: &io::Error) {
    match chrome::missing_in(e) {
        Some(missing) => {
            eprintln!("peek: Chrome cannot start here: libraries it needs are missing");
            eprint!("{}", missing_libraries_help(missing));
        }
        None => {
            eprintln!("peek: the download failed: {e}");
            eprintln!("  To use a browser you have instead, install Chrome or Chromium, or set PEEK_CHROME.");
        }
    }
    eprintln!("  Press any key to close.");
    wait_for_key();
}

/// The Debian packages of the usual libraries a `chrome-headless-shell` needs (on Ubuntu 24.04 apt picks the `t64`
/// package that provides an old name, as for `libglib2.0-0`).
const LIBRARY_PACKAGES: &[(&str, &str)] = &[
    ("libnss3.so", "libnss3"),
    ("libnssutil3.so", "libnss3"),
    ("libsmime3.so", "libnss3"),
    ("libnspr4.so", "libnspr4"),
    ("libatk-1.0.so.0", "libatk1.0-0"),
    ("libatk-bridge-2.0.so.0", "libatk-bridge2.0-0"),
    ("libatspi.so.0", "libatspi2.0-0"),
    ("libcups.so.2", "libcups2"),
    ("libdrm.so.2", "libdrm2"),
    ("libgbm.so.1", "libgbm1"),
    ("libxkbcommon.so.0", "libxkbcommon0"),
    ("libXcomposite.so.1", "libxcomposite1"),
    ("libXdamage.so.1", "libxdamage1"),
    ("libXfixes.so.3", "libxfixes3"),
    ("libXrandr.so.2", "libxrandr2"),
    ("libasound.so.2", "libasound2"),
    ("libpango-1.0.so.0", "libpango-1.0-0"),
    ("libcairo.so.2", "libcairo2"),
    ("libdbus-1.so.3", "libdbus-1-3"),
    ("libexpat.so.1", "libexpat1"),
    ("libxshmfence.so.1", "libxshmfence1"),
    ("libglib-2.0.so.0", "libglib2.0-0"),
    ("libgobject-2.0.so.0", "libglib2.0-0"),
    ("libgio-2.0.so.0", "libglib2.0-0"),
    ("libX11.so.6", "libx11-6"),
    ("libXext.so.6", "libxext6"),
    ("libxcb.so.1", "libxcb1"),
];

/// The packages renamed by the 64-bit `time_t` transition (Ubuntu 24.04, Debian 13): there the old names are
/// virtual packages, which `apt-get install` refuses.
const T64_RENAMED: &[&str] =
    ["libasound2", "libglib2.0-0", "libatk1.0-0", "libatk-bridge2.0-0", "libatspi2.0-0", "libcups2"].as_slice();

/// Whether this system's packages have the `t64` names: Ubuntu 24.04 and later, Debian 13 and later, by
/// `/etc/os-release` (`ID`, `VERSION_ID`).
pub fn t64_names(os_release: &str) -> bool {
    let field = |key: &str| {
        os_release.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).map(|v| v.trim_matches('"'))
    };
    let major = |v: &str| v.split('.').next().and_then(|m| m.parse::<u32>().ok()).unwrap_or(0);
    match (field("ID"), field("VERSION_ID")) {
        (Some("ubuntu"), Some(v)) => major(v) >= 24,
        (Some("debian"), Some(v)) => major(v) >= 13,
        _ => false,
    }
}

/// What to tell the user about the libraries `ldd` found missing, on this system: one `apt-get` line for the ones
/// the table knows, and the others by name.
pub fn missing_libraries_help(missing: &[String]) -> String {
    let os_release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    missing_libraries_help_for(missing, t64_names(&os_release))
}

/// `missing_libraries_help`, with the packages' `t64` names when `t64` is set.
pub fn missing_libraries_help_for(missing: &[String], t64: bool) -> String {
    let mut packages: Vec<String> = Vec::new();
    let mut unknown: Vec<&str> = Vec::new();
    for lib in missing {
        match LIBRARY_PACKAGES.iter().find(|(l, _)| l == lib) {
            Some((_, p)) => {
                let p = if t64 && T64_RENAMED.contains(p) { format!("{p}t64") } else { p.to_string() };
                if !packages.contains(&p) {
                    packages.push(p);
                }
            }
            None => unknown.push(lib),
        }
    }
    let mut out = String::from("  Chrome needs libraries this system does not have.\n");
    if !packages.is_empty() {
        out.push_str(&format!("  sudo apt-get install --no-install-recommends {}\n", packages.join(" ")));
    }
    if !unknown.is_empty() {
        out.push_str(&format!("  Also missing: {}\n", unknown.join(", ")));
    }
    out
}

/// A Chrome exists: the found one, or peek's own `chrome-headless-shell` downloaded now, with the progress lines on
/// stderr (the viewer's pane, before the driver takes it). On a failure the failure screen is shown
/// (`chrome_failure`: a key is waited for), then the error is returned.
pub fn ensure_chrome() -> io::Result<PathBuf> {
    let env = locate_env();
    if let Some(found) = chrome::locate(&env) {
        return Ok(found);
    }
    download_chrome(&env.cache, &chrome_feed()).inspect_err(chrome_failure)
}

/// peek's own `chrome-headless-shell` into `cache`, drawn as Playwright's `install` draws its download.
fn download_chrome(cache: &Path, feed: &str) -> io::Result<PathBuf> {
    use indicatif::{ProgressBar, ProgressStyle};
    let mut bar: Option<ProgressBar> = None;
    let shown = shown_path(cache);
    // "Unpacking…" waits on its line for "done", or for an error to break it
    let mut unpacking = false;
    let result = chrome::ensure(cache, feed, &mut |p| match p {
        Progress::Found { version, platform, bytes } => {
            // only once a download starts: a viewer that waited for another one's download says nothing
            eprintln!("peek: no Chrome found; downloading the latest chrome-headless-shell (Chrome for Testing)");
            let size = bytes.map_or(String::new(), |b| format!(" \u{b7} {}", indicatif::BinaryBytes(b)));
            eprintln!("  chrome-headless-shell {version} \u{b7} {platform}{size}");
            let b = ProgressBar::new(bytes.unwrap_or(0));
            let template =
                "  [{bar:28}] {percent:>3}%  {binary_bytes}/{binary_total_bytes}  {binary_bytes_per_sec}  ETA {eta}";
            if let Ok(style) = ProgressStyle::with_template(template) {
                b.set_style(style.progress_chars("\u{2588}\u{2588}\u{2591}"));
            }
            bar = Some(b);
        }
        Progress::Downloaded(n) => {
            if let Some(b) = &bar {
                b.set_position(n);
            }
        }
        Progress::Unpacking => {
            if let Some(b) = bar.take() {
                b.finish();
                // the bar's line stays; the next one starts below it (nothing is drawn without a terminal)
                if !b.is_hidden() {
                    eprintln!();
                }
            }
            eprint!("  Unpacking\u{2026}");
            unpacking = true;
        }
        Progress::Done(_) => {
            eprintln!(" done ({} in {shown})", indicatif::BinaryBytes(folder_size(cache)));
            unpacking = false;
        }
    });
    if result.is_err() && unpacking {
        eprintln!();
    }
    result
}

/// `path` with the home folder as `~`.
fn shown_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    match path.strip_prefix(&home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

/// The bytes of the files under `dir`.
fn folder_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .filter_map(|e| e.ok())
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => folder_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// One key from the terminal, its mode raw meanwhile; at once when there is no terminal.
fn wait_for_key() {
    // SAFETY: termios on stdin, read back and restored; read(2) into a one-byte buffer.
    unsafe {
        let mut saved: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(0, &mut saved) != 0 {
            return;
        }
        let mut raw = saved;
        raw.c_lflag &= !(libc::ICANON | libc::ECHO);
        raw.c_cc[libc::VMIN] = 1;
        raw.c_cc[libc::VTIME] = 0;
        libc::tcsetattr(0, libc::TCSANOW, &raw);
        let mut byte = 0u8;
        libc::read(0, &mut byte as *mut u8 as *mut libc::c_void, 1);
        libc::tcsetattr(0, libc::TCSANOW, &saved);
    }
}

/// The viewer's background check for a newer `chrome-headless-shell`, on a thread of its own: it shows nothing, and
/// `log` gets what it did. Being offline only skips it.
pub fn update_chrome_in_background(log: impl Fn(String) + Send + 'static) {
    let (cache, feed) = (locate_env().cache, chrome_feed());
    std::thread::spawn(move || match chrome::check_for_update(&cache, &feed) {
        Ok(Some(version)) => log(format!("chrome: installed chrome-headless-shell {version} for the next viewer")),
        Ok(None) => log("chrome: up to date".into()),
        Err(e) => log(format!("chrome: update check skipped: {e}")),
    });
}

/// `peek chrome`: which Chrome peek would use and where it came from; with none, the download, as a viewer would.
pub fn chrome_command() -> io::Result<()> {
    let env = locate_env();
    match chrome_candidates(&env).into_iter().next() {
        Some((path, source)) => println!("{} (from {})", path.display(), source.describe()),
        None => {
            let path = download_chrome(&env.cache, &chrome_feed()).inspect_err(|e| {
                if let Some(missing) = chrome::missing_in(e) {
                    eprint!("{}", missing_libraries_help(missing));
                }
            })?;
            println!("{} (from {})", path.display(), Source::Cache.describe());
        }
    }
    Ok(())
}
