//! Starting Chrome for one viewer: headless, CDP on a pipe (its fds 3 and 4: no TCP port), a profile folder of
//! peek's own. Chrome starts with its sandbox; only a start that exits before answering (some containers, AppArmor
//! rules, root) is retried with `--no-sandbox`. On Linux the child gets SIGKILL when the thread that started it ends
//! (`PR_SET_PDEATHSIG`): the viewer quits by `process::exit`, so no `Drop` would stop it. It also exits when its pipe
//! closes.
use super::pipe::{Connection, Frames};
use crate::base::platform::Poster;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long a start may take to answer its first call before it is given up.
const ANSWER_WITHIN: Duration = Duration::from_secs(30);

/// A started Chrome, its connection, and whether it runs with its sandbox.
pub struct Launched {
    pub child: Child,
    pub conn: Connection,
    pub sandboxed: bool,
}

/// Start `chrome` with the profile folder `profile`; the connection posts to the main loop through `poster`. Call it
/// on the main thread: on Linux the child dies with the thread that started it.
pub fn launch(chrome: &Path, profile: &Path, poster: Poster) -> io::Result<Launched> {
    let (child, to_chrome, from_chrome, sandboxed) = match start(chrome, profile, true)? {
        Start::Answered(child, to, from) => (child, to, from, true),
        Start::Exited(_) => match start(chrome, profile, false)? {
            Start::Answered(child, to, from) => (child, to, from, false),
            Start::Exited(how) => return Err(io::Error::other(format!("{} did not start: {how}", chrome.display()))),
        },
    };
    Ok(Launched { child, conn: Connection::new(to_chrome, from_chrome, poster), sandboxed })
}

/// The flags of a start.
fn flags(profile: &Path, sandbox: bool) -> Vec<String> {
    let mut flags: Vec<String> = ["--headless", "--remote-debugging-pipe", "--hide-scrollbars", "--no-first-run"]
        .into_iter()
        .map(String::from)
        .collect();
    flags.push(format!("--user-data-dir={}", profile.display()));
    // macOS: never ask the user's keychain (a Chrome profile's encryption key lives there)
    flags.push("--use-mock-keychain".into());
    if !sandbox {
        flags.push("--no-sandbox".into());
    }
    flags
}

/// How one start went.
enum Start {
    /// It answered its first call: the child, and the pipe's ends to write to and read from.
    Answered(Child, File, File),
    /// It exited before answering, with this status.
    Exited(String),
}

/// One start: Chrome with or without its sandbox, then one call (`Browser.getVersion`) it must answer.
fn start(chrome: &Path, profile: &Path, sandbox: bool) -> io::Result<Start> {
    // Chrome reads its fd 3 and writes its fd 4; std's pipes are close-on-exec, so only the copies made below pass
    let (chrome_reads, to_chrome) = io::pipe()?;
    let (from_chrome, chrome_writes) = io::pipe()?;
    let (r, w) = (chrome_reads.as_raw_fd(), chrome_writes.as_raw_fd());
    let mut cmd = Command::new(chrome);
    cmd.args(flags(profile, sandbox)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // SAFETY: between fork and exec the closure calls only async-signal-safe functions (fcntl, dup2, close, prctl)
    // on fds it was given, and allocates nothing.
    unsafe {
        cmd.pre_exec(move || wire_fds(r, w));
    }
    let mut child = cmd.spawn()?;
    // the parent's copies of Chrome's ends go, so a Chrome that exits closes the pipe
    drop((chrome_reads, chrome_writes));
    let mut to_chrome = File::from(OwnedFd::from(to_chrome));
    let from_chrome = File::from(OwnedFd::from(from_chrome));
    if to_chrome.write_all(b"{\"id\":0,\"method\":\"Browser.getVersion\"}\0").is_err() {
        return Ok(Start::Exited(exit_status(&mut child)));
    }
    // the first reply, read on a thread so a Chrome that neither answers nor exits cannot hold the caller forever
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut from_chrome = from_chrome;
        let answered = first_message(&mut from_chrome);
        let _ = tx.send((from_chrome, answered));
    });
    // the main process exiting counts too: a helper it started may hold the pipe open after it
    let deadline = Instant::now() + ANSWER_WITHIN;
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok((from_chrome, true)) => return Ok(Start::Answered(child, to_chrome, from_chrome)),
            Ok((_, false)) => return Ok(Start::Exited(exit_status(&mut child))),
            Err(_) => {
                if let Some(status) = child.try_wait()? {
                    return Ok(Start::Exited(status.to_string()));
                }
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(io::Error::new(io::ErrorKind::TimedOut, format!("Chrome did not answer within {ANSWER_WITHIN:?}")))
}

/// In the child, before exec: Chrome's ends of the pipe as fds 3 and 4, and on Linux death with the parent thread.
fn wire_fds(r: i32, w: i32) -> io::Result<()> {
    // SAFETY: plain fd calls; see `start`.
    unsafe {
        // copies above 4 first, so `r` or `w` being 3 or 4 cannot be overwritten before it is copied
        let (a, b) = (libc::fcntl(r, libc::F_DUPFD, 10), libc::fcntl(w, libc::F_DUPFD, 10));
        if a < 0 || b < 0 || libc::dup2(a, 3) < 0 || libc::dup2(b, 4) < 0 {
            return Err(io::Error::last_os_error());
        }
        libc::close(a);
        libc::close(b);
        #[cfg(target_os = "linux")]
        if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Reads up to the end of Chrome's first message (and no further: what follows belongs to the connection). False
/// when the pipe closed first.
fn first_message(from_chrome: &mut File) -> bool {
    let mut frames = Frames::default();
    let mut byte = [0u8];
    loop {
        match from_chrome.read(&mut byte) {
            Ok(0) => return false,
            Ok(_) if !frames.push(&byte).is_empty() => return true,
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
}

/// How the child ended, once it has.
fn exit_status(child: &mut Child) -> String {
    child.wait().map_or_else(|e| e.to_string(), |status| status.to_string())
}

/// A Chrome for tests: `$PEEK_CHROME`, then the usual names on `PATH`, then the macOS apps (Chrome, Brave). The
/// locator replaces this for real use.
pub fn find_for_tests() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PEEK_CHROME").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let names =
        ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "brave-browser"];
    let path = std::env::var_os("PATH").unwrap_or_default();
    let on_path =
        names.iter().find_map(|name| std::env::split_paths(&path).map(|dir| dir.join(name)).find(|p| p.is_file()));
    let apps = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
    ];
    on_path.or_else(|| apps.iter().map(PathBuf::from).find(|p| p.is_file()))
}
