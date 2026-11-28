//! The Linux viewer's Chrome (spec "Which Chrome"): the found browsers tried in order, peek's own
//! `chrome-headless-shell` downloaded as the last resort with the progress drawn (`indicatif`), the failure screen
//! before the driver starts, the background update, and `peek chrome`. The finding, caching and downloading are
//! `cdp::chrome`'s; this draws and decides.
use crate::base::platform::Poster;
use crate::cdp::chrome::{self, LocateEnv, Progress, Source};
use crate::cdp::launch::{launch_within, Launched};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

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

/// What `launch_first` does with remembered skips (`chrome::remember_skip`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skips {
    /// A viewer's start, with the full wait: a remembered browser is skipped at once, and a found one that fails is
    /// remembered.
    Remember,
    /// `peek chrome`'s probe, with a shorter wait: every browser is tried, nothing is recorded, and a remembered one
    /// that answers now is forgotten.
    Probe,
}

/// The first of `candidates` that starts and answers within `answer_within`, and which it was. One that fails or
/// does not answer is skipped, with its reason logged, and the next is tried; what a failed attempt left in
/// `profile` (a folder for Chrome's profile alone) is emptied first.
///
/// With `Skips::Remember`, a found browser (on `PATH`, or an app) that failed is remembered in `cache`, so later
/// starts skip it at once until it changes or the record expires. One named by `$PEEK_CHROME` is always tried, and
/// peek's own shell is checked again at each start (it may lack libraries since installed).
pub fn launch_first(
    candidates: &[(PathBuf, Source)],
    cache: &Path,
    profile: &Path,
    poster: Poster,
    answer_within: Duration,
    skips: Skips,
    log: &mut dyn FnMut(String),
) -> Option<(Launched, PathBuf)> {
    let mut tried = false;
    for (chrome, source) in candidates {
        let found = matches!(source, Source::Path | Source::App);
        let remembered = if found { chrome::remembered_skip(cache, chrome) } else { None };
        if let (Some(skip), Skips::Remember) = (&remembered, skips) {
            log(format!("chrome: skipped {}: remembered: {}", chrome.display(), skip.reason));
            continue;
        }
        if tried {
            empty(profile);
        }
        tried = true;
        match launch_within(chrome, profile, poster.clone(), answer_within) {
            Ok(started) => {
                if remembered.is_some() {
                    chrome::forget_skip(cache, chrome);
                    log(format!("chrome: {} answers now; its remembered skip is cleared", chrome.display()));
                }
                return Some((started, chrome.clone()));
            }
            Err(e) => {
                log(format!("chrome: skipped {}: {e}", chrome.display()));
                if found && skips == Skips::Remember {
                    chrome::remember_skip(cache, chrome, &e.to_string());
                }
            }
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
    let started = |launched, chrome: PathBuf, source| {
        let hold = chrome::hold(cache, &chrome);
        StartedChrome { launched, chrome, source, hold }
    };
    let first = launch_first(candidates, cache, profile, poster.clone(), answer_within, Skips::Remember, log);
    if let Some((launched, chrome)) = first {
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

/// Why `shell` cannot start: its missing libraries when `ldd` names some, else that it did not start.
fn cannot_start(shell: &Path) -> io::Error {
    let missing = chrome::missing_for(shell);
    if missing.is_empty() {
        io::Error::other(chrome::DidNotStart(format!("{} did not start or answer", shell.display())))
    } else {
        io::Error::other(chrome::MissingLibraries(missing))
    }
}

/// The failure screen's text, by where the error came from: missing libraries (with the `apt-get` line), a Chrome
/// that did not start, or a download that failed.
pub fn failure_text(e: &io::Error) -> String {
    let hint = "install Chrome or Chromium, or set PEEK_CHROME.";
    let mut out = match chrome::missing_in(e) {
        Some(missing) => {
            let help = missing_libraries_help(missing);
            format!("peek: Chrome cannot start here: libraries it needs are missing\n{help}")
        }
        None if chrome::did_not_start(e) => {
            format!("peek: Chrome did not start: {e}\n  To use another browser, {hint}\n")
        }
        None => format!("peek: the download failed: {e}\n  To use a browser you have instead, {hint}\n"),
    };
    out.push_str("  Press any key to close.\n");
    out
}

/// The failure screen before the driver starts: `failure_text`, and a key to close.
pub fn chrome_failure(e: &io::Error) {
    eprint!("{}", failure_text(e));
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
        Progress::Waiting => eprintln!("peek: another viewer is downloading Chrome; waiting\u{2026}"),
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

/// How long `peek chrome` gives each browser to answer.
const PROBE_WITHIN: Duration = Duration::from_secs(5);

/// `peek chrome`: which Chrome peek would use and where it came from, each candidate started to see it answer (one
/// that does not is skipped, with why). Its wait is shorter than a viewer's, so it records no skip; it tries a
/// remembered browser again, and forgets the record when it answers now. With none, the download, as a viewer
/// would, and the downloaded shell started too. One that could not be checked is marked so.
pub fn chrome_command() -> io::Result<()> {
    let env = locate_env();
    let candidates = chrome_candidates(&env);
    let profile = std::env::temp_dir().join(format!("peek-chrome-probe-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&profile);
    let main = crate::portable::main_loop::ChannelLoop::new();
    let poster = crate::base::platform::MainLoop::poster(&main);
    let mut log = |line: String| println!("  {}", line.trim_start_matches("chrome: "));
    let probe = launch_first(&candidates, &env.cache, &profile, poster.clone(), PROBE_WITHIN, Skips::Probe, &mut log);
    let result = match probe {
        Some((mut started, chrome)) => {
            crate::cdp::launch::stop(&mut started.child);
            let source = candidates.iter().find(|(p, _)| *p == chrome).map_or(Source::Path, |(_, s)| *s);
            println!("{} (from {})", chrome.display(), source.describe());
            Ok(())
        }
        None if candidates.iter().any(|(_, s)| *s == Source::Cache) => {
            let shell = candidates.iter().find(|(_, s)| *s == Source::Cache).map(|(p, _)| p.clone()).unwrap();
            println!("{} (from {}; did not answer)", shell.display(), Source::Cache.describe());
            Err(cannot_start(&shell))
        }
        None => match download_chrome(&env.cache, &chrome_feed()) {
            Ok(shell) => {
                match launch_within(&shell, &profile, poster, PROBE_WITHIN) {
                    Ok(mut started) => {
                        crate::cdp::launch::stop(&mut started.child);
                        println!("{} (from {})", shell.display(), Source::Cache.describe());
                    }
                    Err(e) => println!("{} (from {}; not verified: {e})", shell.display(), Source::Cache.describe()),
                }
                Ok(())
            }
            Err(e) => {
                if let Some(missing) = chrome::missing_in(&e) {
                    eprint!("{}", missing_libraries_help(missing));
                }
                Err(e)
            }
        },
    };
    let _ = std::fs::remove_dir_all(&profile);
    result
}
