//! Which Chrome (spec "Which Chrome"): `$PEEK_CHROME`, then a Chromium-family browser on `PATH`, then peek's own
//! `chrome-headless-shell` in the cache (`<cache>/<version>/`), downloaded from Chrome for Testing when there is none
//! and updated in the background. Nothing here names a Chrome version: the feed does.
//!
//! The cache: a lock file (`<cache>/.lock`) covers each download and prune, so two viewers never download at once
//! and the second uses the first one's copy. A download is unpacked into a temporary folder in the cache, checked to
//! run (`--version`), and renamed into place, so no half-unpacked version is ever seen. A version a running viewer
//! holds (`hold`) is never pruned. The progress is reported as `Progress` events; drawing it is the caller's.
use crate::base::proc::output_within;
use serde_json::Value;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The browsers looked for on `PATH`, in order.
pub const NAMES: [&str; 6] =
    ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "brave-browser"];

/// The executable inside a version's folder, as Chrome for Testing's zip lays it out.
const SHELL: &str = "chrome-headless-shell";

/// How long a downloaded Chrome may take to answer `--version`.
const VERSION_WITHIN: Duration = Duration::from_secs(20);

/// Where the locator looks.
pub struct LocateEnv {
    /// `$PEEK_CHROME`.
    pub peek_chrome: Option<PathBuf>,
    /// `$PATH`'s folders.
    pub path: Vec<PathBuf>,
    /// peek's cache of `chrome-headless-shell` versions.
    pub cache: PathBuf,
}

/// Where a candidate came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    PeekChrome,
    Path,
    /// An installed browser outside `PATH` (the composition module adds the macOS apps).
    App,
    Cache,
}

impl Source {
    /// The source as `peek chrome` names it.
    pub fn describe(self) -> &'static str {
        match self {
            Source::PeekChrome => "PEEK_CHROME",
            Source::Path => "PATH",
            Source::App => "an installed app",
            Source::Cache => "peek's cache",
        }
    }
}

/// A Chrome that cannot start for want of shared libraries: their names, as `ldd` gives them. Carried in the
/// `io::Error` of `ensure` and `check_for_update` (`missing_in` reads it back).
#[derive(Debug)]
pub struct MissingLibraries(pub Vec<String>);

impl std::fmt::Display for MissingLibraries {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{SHELL} cannot start: missing {}", self.0.join(", "))
    }
}

impl std::error::Error for MissingLibraries {}

/// A Chrome that was found or downloaded but did not start or answer, with why. Carried in an `io::Error`, so the
/// failure screen can tell it from a download that failed.
#[derive(Debug)]
pub struct DidNotStart(pub String);

impl std::fmt::Display for DidNotStart {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DidNotStart {}

/// Whether an error is a `DidNotStart`.
pub fn did_not_start(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|e| e.is::<DidNotStart>())
}

/// The missing libraries an error carries, if it is that.
pub fn missing_in(e: &io::Error) -> Option<&[String]> {
    e.get_ref()?.downcast_ref::<MissingLibraries>().map(|m| m.0.as_slice())
}

/// The libraries `exe` cannot find, by `ldd` (from `PATH`, else `/usr/bin`); none where there is no `ldd` (macOS).
pub fn missing_for(exe: &Path) -> Vec<String> {
    let run = |ldd: &str| output_within(Command::new(ldd).arg(exe), Duration::from_secs(10));
    let out = run("ldd").or_else(|_| run("/usr/bin/ldd"));
    out.map(|o| missing_libraries(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

/// What a download reports, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Another viewer holds the cache's lock (it is downloading): this one waits for it.
    Waiting,
    /// The build to fetch, and its size when the server says.
    Found { version: String, platform: String, bytes: Option<u64> },
    /// The bytes downloaded so far.
    Downloaded(u64),
    Unpacking,
    /// The installed executable.
    Done(PathBuf),
}

/// Every Chrome the locator finds, in the spec's order: `$PEEK_CHROME` (when set, whether or not it is there: a
/// launch that fails says so), the `NAMES` on `PATH` (by name, then by folder), then the cached versions, newest
/// first.
pub fn candidates(env: &LocateEnv) -> Vec<(PathBuf, Source)> {
    let mut out: Vec<(PathBuf, Source)> = Vec::new();
    if let Some(p) = env.peek_chrome.as_ref().filter(|p| !p.as_os_str().is_empty()) {
        out.push((p.clone(), Source::PeekChrome));
    }
    for name in NAMES {
        for dir in &env.path {
            let p = dir.join(name);
            if executable(&p) && !out.iter().any(|(q, _)| *q == p) {
                out.push((p, Source::Path));
            }
        }
    }
    // every cached version, newest first: one that does not run falls back to an older one
    out.extend(versions(&env.cache).into_iter().map(|(_, exe)| (exe, Source::Cache)));
    out
}

/// The first of `candidates`.
pub fn locate(env: &LocateEnv) -> Option<PathBuf> {
    candidates(env).into_iter().next().map(|(p, _)| p)
}

fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Chrome for Testing's name for this machine's platform.
pub fn platform() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "aarch64") => "linux-arm64",
        ("macos", "aarch64") => "mac-arm64",
        ("macos", _) => "mac-x64",
        _ => "linux64",
    }
}

/// The Stable version in Chrome for Testing's `last-known-good-versions-with-downloads.json`, and its
/// `chrome-headless-shell` download for `platform`.
pub fn latest_stable(json: &str, platform: &str) -> Option<(String, String)> {
    let feed: Value = serde_json::from_str(json).ok()?;
    let stable = &feed["channels"]["Stable"];
    let version = stable["version"].as_str()?.to_string();
    let url = stable["downloads"][SHELL].as_array()?.iter().find(|d| d["platform"] == platform)?["url"].as_str()?;
    Some((version, url.to_string()))
}

/// Whether version `a` is newer than `b`, comparing their dotted numbers as numbers.
pub fn newer(a: &str, b: &str) -> bool {
    order(a, b).is_gt()
}

/// Two versions in the order of their dotted numbers.
fn order(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |v: &str| v.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parts(a).cmp(&parts(b))
}

/// The newest cached version that holds an executable, and the executable.
pub fn newest(cache: &Path) -> Option<(String, PathBuf)> {
    versions(cache).into_iter().next()
}

/// The cached versions that hold an executable, newest first.
fn versions(cache: &Path) -> Vec<(String, PathBuf)> {
    let Ok(dir) = fs::read_dir(cache) else { return Vec::new() };
    let mut found: Vec<(String, PathBuf)> = dir
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !is_version(&name) {
                return None;
            }
            shell_in(&e.path()).map(|exe| (name, exe))
        })
        .collect();
    found.sort_by(|a, b| order(&b.0, &a.0));
    found
}

/// Dotted numbers: what a version, and so a cached version's folder, is named.
fn is_version(name: &str) -> bool {
    name.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The executable in a version's (or a download's) folder: `chrome-headless-shell-<platform>/chrome-headless-shell`.
fn shell_in(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path().join(SHELL))
        .find(|p| executable(p))
}

/// A cached Chrome, `--version`-checked: downloaded when the cache has none. Under the cache's lock, so a second
/// caller waits for the first one's download and gets the same path; it then reports nothing.
pub fn ensure(cache: &Path, feed_url: &str, on_progress: &mut dyn FnMut(Progress)) -> io::Result<PathBuf> {
    let _lock = lock_saying(cache, on_progress)?;
    if let Some((_, exe)) = newest(cache) {
        return Ok(exe);
    }
    let (version, url) = stable(feed_url)?;
    // the first shell is kept even when it lacks libraries: installing them is then enough
    install(cache, &version, &url, on_progress, true)
}

/// The background check: when the feed's Stable is newer than the newest cached version, download it beside the old
/// one and prune to the two newest (keeping any a running viewer holds). The new version, or `None` when nothing
/// was newer or nothing is cached (a browser on `PATH` updates itself). An unreachable feed is an `Err`, and changes
/// nothing.
pub fn check_for_update(cache: &Path, feed_url: &str) -> io::Result<Option<String>> {
    let (version, url) = stable(feed_url)?;
    match newest(cache) {
        Some((have, _)) if newer(&version, &have) => {}
        _ => return Ok(None),
    }
    let _lock = lock(cache)?;
    // another viewer may have installed it meanwhile
    if newest(cache).is_some_and(|(have, _)| !newer(&version, &have)) {
        return Ok(None);
    }
    // an update that cannot start is not kept: it would be the newest, ahead of the version that runs
    install(cache, &version, &url, &mut |_| {}, false)?;
    prune(cache);
    Ok(Some(version))
}

/// Mark the version of `cache` that `exe` belongs to as in use for as long as the returned file is open: `prune`
/// leaves it. `None` for an executable that is not in a version's folder of `cache` (a browser on `PATH`).
pub fn hold(cache: &Path, exe: &Path) -> Option<File> {
    let version = exe.strip_prefix(cache).ok()?.components().next()?.as_os_str().to_str()?;
    if !is_version(version) {
        return None;
    }
    let file = File::create(cache.join(version).join(".in-use")).ok()?;
    file.lock_shared().ok()?;
    Some(file)
}

/// The versions beyond the two newest, removed unless held.
fn prune(cache: &Path) {
    for (_, exe) in versions(cache).into_iter().skip(2) {
        let Some(dir) = exe.parent().and_then(Path::parent) else { continue };
        let in_use = File::create(dir.join(".in-use")).map(|f| f.try_lock().is_err()).unwrap_or(false);
        if !in_use {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// The cache's lock, as `lock`; when another holds it, `Progress::Waiting` first.
fn lock_saying(cache: &Path, on_progress: &mut dyn FnMut(Progress)) -> io::Result<File> {
    fs::create_dir_all(cache)?;
    let file = File::create(cache.join(".lock"))?;
    match file.try_lock() {
        Ok(()) => return Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => on_progress(Progress::Waiting),
        Err(std::fs::TryLockError::Error(e)) => return Err(e),
    }
    file.lock()?;
    Ok(file)
}

/// The cache's lock, held until the file is dropped.
fn lock(cache: &Path) -> io::Result<File> {
    fs::create_dir_all(cache)?;
    let file = File::create(cache.join(".lock"))?;
    file.lock()?;
    Ok(file)
}

/// The feed's Stable version and its download for this platform.
fn stable(feed_url: &str) -> io::Result<(String, String)> {
    let json = agent(feed_url).get(feed_url).call().map_err(http)?.into_string()?;
    let (version, url) = latest_stable(&json, platform()).ok_or_else(|| {
        let msg = format!("no Stable chrome-headless-shell for {} in the feed", platform());
        io::Error::new(io::ErrorKind::InvalidData, msg)
    })?;
    // the version names a folder in the cache: dotted numbers only, never a path
    if !is_version(&version) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("the feed's version {version:?} is no version")));
    }
    // a Chrome to run comes over https (a test's local server aside)
    if !url.starts_with("https://") && !loopback(&url) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("the download {url} is not https")));
    }
    Ok((version, url))
}

/// HTTP for `url` with bounded waits, through `$HTTPS_PROXY` and the like when they are set; never for this machine
/// itself (`127.0.0.1`, `localhost`, `[::1]`: a local server is reached directly).
fn agent(url: &str) -> ureq::Agent {
    let local = loopback(url);
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .try_proxy_from_env(!local)
        .build()
}

/// Whether `url` names this machine itself.
fn loopback(url: &str) -> bool {
    let host = url.split("://").nth(1).unwrap_or("").split(['/', ':']).next().unwrap_or("");
    matches!(host, "127.0.0.1" | "localhost" | "[")
}

fn http(e: ureq::Error) -> io::Error {
    io::Error::other(e.to_string())
}

/// Download `url` as `version`, unpack it, check it runs, and move it into place; the temporary folder goes whatever
/// happens. The caller holds the lock.
/// `keep_missing`: keep a shell that does not run for want of libraries in place (the error still says so), as the
/// first download does.
fn install(
    cache: &Path,
    version: &str,
    url: &str,
    on_progress: &mut dyn FnMut(Progress),
    keep_missing: bool,
) -> io::Result<PathBuf> {
    // what an interrupted download left (a viewer closed meanwhile): nobody else downloads while the lock is held
    for entry in fs::read_dir(cache)?.filter_map(|e| e.ok()) {
        if entry.file_name().to_string_lossy().starts_with(".download-") {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    let tmp = cache.join(format!(".download-{version}-{}", std::process::id()));
    fs::create_dir_all(&tmp)?;
    let result = install_in(&tmp, cache, version, url, on_progress, keep_missing);
    let _ = fs::remove_dir_all(&tmp);
    let exe = result?;
    on_progress(Progress::Done(exe.clone()));
    Ok(exe)
}

fn install_in(
    tmp: &Path,
    cache: &Path,
    version: &str,
    url: &str,
    on_progress: &mut dyn FnMut(Progress),
    keep_missing: bool,
) -> io::Result<PathBuf> {
    let response = agent(url).get(url).call().map_err(http)?;
    let bytes = response.header("Content-Length").and_then(|n| n.parse::<u64>().ok());
    on_progress(Progress::Found { version: version.into(), platform: platform().into(), bytes });
    let zip_path = tmp.join("download.zip");
    let mut out = File::create(&zip_path)?;
    let mut reader = response.into_reader();
    let (mut buf, mut got) = (vec![0u8; 256 * 1024], 0u64);
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        out.write_all(&buf[..n])?;
        got += n as u64;
        on_progress(Progress::Downloaded(got));
    }
    out.flush()?;
    if let Some(want) = bytes.filter(|&want| want != got) {
        let msg = format!("the download stopped at {got} of {want} bytes");
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, msg));
    }
    on_progress(Progress::Unpacking);
    let unpacked = tmp.join("unpacked");
    zip::ZipArchive::new(File::open(&zip_path)?)
        .and_then(|mut z| z.extract(&unpacked))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("unpacking: {e}")))?;
    let exe = shell_in(&unpacked)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("no {SHELL} in the download")))?;
    let out = output_within(Command::new(&exe).arg("--version"), VERSION_WITHIN)?;
    // most often a shell that does not run lacks libraries: then it is kept, so installing them is enough (the next
    // start checks it again); any other failure is not installed
    let missing = if out.status.success() { Vec::new() } else { missing_for(&exe) };
    if !out.status.success() && missing.is_empty() {
        return Err(io::Error::other(format!("the downloaded {SHELL} --version failed: {}", out.status)));
    }
    if !missing.is_empty() && !keep_missing {
        return Err(io::Error::other(MissingLibraries(missing)));
    }
    let target = cache.join(version);
    let _ = fs::remove_dir_all(&target);
    fs::rename(&unpacked, &target)?;
    let installed = target.join(exe.strip_prefix(&unpacked).map_err(io::Error::other)?);
    if !missing.is_empty() {
        return Err(io::Error::other(MissingLibraries(missing)));
    }
    Ok(installed)
}

/// The libraries `ldd` reports `=> not found`, by name.
pub fn missing_libraries(ldd_output: &str) -> Vec<String> {
    ldd_output
        .lines()
        .filter(|l| l.contains("=> not found"))
        .filter_map(|l| l.split_whitespace().next().map(String::from))
        .collect()
}

/// A browser that did not start or answer, remembered (`<cache>/skip.json`) so later starts skip it at once: with its
/// modification time then, so an update (a new time) clears it, when it was recorded, so it ends after
/// `SKIP_FOR` (a browser slow once, on a loaded machine, is tried again), and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skip {
    pub path: PathBuf,
    /// Nanoseconds since the epoch.
    pub modified: u64,
    /// Seconds since the epoch.
    pub at: u64,
    pub reason: String,
}

/// How long a remembered skip lasts.
pub const SKIP_FOR: Duration = Duration::from_secs(7 * 24 * 3600);

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn skip_file(cache: &Path) -> PathBuf {
    cache.join("skip.json")
}

/// The remembered skips, as stored.
pub fn skipped(cache: &Path) -> Vec<Skip> {
    let Ok(text) = fs::read_to_string(skip_file(cache)) else { return Vec::new() };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    items
        .iter()
        .filter_map(|v| {
            let path = PathBuf::from(v["path"].as_str()?);
            let (modified, at) = (v["modified"].as_u64()?, v["at"].as_u64()?);
            Some(Skip { path, modified, at, reason: v["reason"].as_str()?.to_string() })
        })
        .collect()
}

fn save_skips(cache: &Path, skips: &[Skip]) {
    let items: Vec<Value> = skips
        .iter()
        .map(|s| {
            let path = s.path.to_string_lossy();
            serde_json::json!({"path": path, "modified": s.modified, "at": s.at, "reason": s.reason})
        })
        .collect();
    // a name of its own per write: two threads of one process may write at once
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = cache.join(format!(".skip-{}-{n}.json", std::process::id()));
    let written = fs::create_dir_all(cache).and_then(|()| fs::write(&tmp, Value::Array(items).to_string()));
    if written.is_ok() {
        let _ = fs::rename(&tmp, skip_file(cache));
    }
}

/// When `path` was last changed, in nanoseconds since the epoch.
fn modified(path: &Path) -> Option<u64> {
    let time = fs::metadata(path).and_then(|m| m.modified()).ok()?;
    time.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_nanos() as u64)
}

/// The remembered skip of `path` while it is unchanged and not older than `SKIP_FOR`; a record of a browser changed
/// (or gone) since, or an expired one, is dropped.
pub fn remembered_skip(cache: &Path, path: &Path) -> Option<Skip> {
    let mut skips = skipped(cache);
    let i = skips.iter().position(|s| s.path == path)?;
    let fresh = now_secs().saturating_sub(skips[i].at) < SKIP_FOR.as_secs();
    if fresh && modified(path) == Some(skips[i].modified) {
        return Some(skips[i].clone());
    }
    skips.remove(i);
    save_skips(cache, &skips);
    None
}

/// Forget the skip of `path` (it answered).
pub fn forget_skip(cache: &Path, path: &Path) {
    let skips = skipped(cache);
    if skips.iter().any(|s| s.path == path) {
        save_skips(cache, &skips.into_iter().filter(|s| s.path != path).collect::<Vec<_>>());
    }
}

/// Remember that `path` did not start or answer, and why.
pub fn remember_skip(cache: &Path, path: &Path, reason: &str) {
    let Some(modified) = modified(path) else { return };
    let mut skips: Vec<Skip> = skipped(cache).into_iter().filter(|s| s.path != path).collect();
    skips.push(Skip { path: path.to_path_buf(), modified, at: now_secs(), reason: reason.to_string() });
    save_skips(cache, &skips);
}
