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

/// How long a start may take to answer its first call before it is given up (`launch`).
const ANSWER_WITHIN: Duration = Duration::from_secs(30);

/// A started Chrome, its connection, and whether it runs with its sandbox.
pub struct Launched {
    pub child: Child,
    pub conn: Connection,
    pub sandboxed: bool,
}

/// Start `chrome` with the profile folder `profile`; the connection posts to the main loop through `poster`. On
/// Linux only from the main thread: the child dies with the thread that started it, and an error says so otherwise.
pub fn launch(chrome: &Path, profile: &Path, poster: Poster) -> io::Result<Launched> {
    launch_within(chrome, profile, poster, ANSWER_WITHIN)
}

/// `launch`, with each start given `answer_within` to answer its first call (tests shorten it).
pub fn launch_within(chrome: &Path, profile: &Path, poster: Poster, answer_within: Duration) -> io::Result<Launched> {
    #[cfg(target_os = "linux")]
    // SAFETY: gettid(2) and getpid(2) take no arguments and cannot fail.
    if unsafe { libc::syscall(libc::SYS_gettid) != libc::getpid() as libc::c_long } {
        let msg = "start Chrome from the main thread: it dies with the thread that started it";
        return Err(io::Error::other(msg));
    }
    let (child, to_chrome, from_chrome, sandboxed) = match start(chrome, profile, true, answer_within)? {
        Start::Answered(child, to, from) => (child, to, from, true),
        Start::Exited(_) => match start(chrome, profile, false, answer_within)? {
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
    // never ask the user's keychain (macOS) or keyring (a Linux desktop): a profile's encryption key lives there
    flags.push("--use-mock-keychain".into());
    flags.push("--password-store=basic".into());
    // page scripts off in every renderer from its start, frames from other origins included, as WKWebView's
    // `allowsContentJavaScript = false`; the view's `Emulation.setScriptExecutionDisabled` is a second layer, which
    // covers only the page's own document. peek's own scripts still run (`Runtime.evaluate`).
    flags.push("--blink-settings=scriptEnabled=false".into());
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

/// One start: Chrome with or without its sandbox, then one call (`Browser.getVersion`) it must answer within
/// `answer_within`. Every wait is bounded by it; a start given up is killed.
fn start(chrome: &Path, profile: &Path, sandbox: bool, answer_within: Duration) -> io::Result<Start> {
    let deadline = Instant::now() + answer_within;
    // Chrome reads its fd 3 and writes its fd 4; std's pipes are close-on-exec, so only the copies made below pass
    let (chrome_reads, to_chrome) = io::pipe()?;
    let (from_chrome, chrome_writes) = io::pipe()?;
    let (r, w) = (chrome_reads.as_raw_fd(), chrome_writes.as_raw_fd());
    // SAFETY: getpid(2) cannot fail.
    let parent = unsafe { libc::getpid() };
    let mut cmd = Command::new(chrome);
    cmd.args(flags(profile, sandbox)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // a process group of its own, which its helper processes join: it is stopped as a whole (`webview`'s `Browser`),
    // and a Ctrl+C in the pane reaches the viewer only
    cmd.process_group(0);
    // SAFETY: between fork and exec the closure calls only async-signal-safe functions (fcntl, dup2, close, prctl,
    // getppid, _exit) on values it was given, and allocates nothing.
    unsafe {
        cmd.pre_exec(move || wire_fds(r, w, parent));
    }
    let mut child = cmd.spawn()?;
    // the parent's copies of Chrome's ends go, so a Chrome that exits closes the pipe
    drop((chrome_reads, chrome_writes));
    let mut to_chrome = File::from(OwnedFd::from(to_chrome));
    let from_chrome = File::from(OwnedFd::from(from_chrome));
    if to_chrome.write_all(b"{\"id\":0,\"method\":\"Browser.getVersion\"}\0").is_err() {
        // it took no call: it has exited, or is about to
        return wait_exit(child, deadline);
    }
    // the first reply, read on a thread so a Chrome that neither answers nor exits cannot hold the caller forever
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut from_chrome = from_chrome;
        let answered = first_message(&mut from_chrome);
        let _ = tx.send((from_chrome, answered));
    });
    // the main process exiting counts too: a helper it started may hold the pipe open after it
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok((from_chrome, true)) => return Ok(Start::Answered(child, to_chrome, from_chrome)),
            // the pipe closed without an answer
            Ok((_, false)) => return wait_exit(child, deadline),
            Err(_) => match child.try_wait() {
                Ok(Some(status)) => return Ok(Start::Exited(status.to_string())),
                Ok(None) => {}
                Err(e) => return Err(give_up(child, e)),
            },
        }
    }
    Err(give_up(child, timed_out(answer_within)))
}

/// A start that took no call or closed its pipe: how it exited, waited for until `deadline`, then given up.
fn wait_exit(mut child: Child, deadline: Instant) -> io::Result<Start> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Start::Exited(status.to_string())),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => return Err(give_up(child, io::Error::new(io::ErrorKind::TimedOut, "Chrome did not exit"))),
            Err(e) => return Err(give_up(child, e)),
        }
    }
}

/// Kill and reap a start given up (a killed child is reaped at once), and return `why`.
fn give_up(mut child: Child, why: io::Error) -> io::Error {
    let _ = child.kill();
    let _ = child.wait();
    why
}

fn timed_out(after: Duration) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, format!("Chrome did not answer within {after:?}"))
}

/// In the child, before exec: Chrome's ends of the pipe as fds 3 and 4, and on Linux death with the parent thread.
/// `parent` is the starting process: when it is gone before `prctl` took effect, the child exits at once.
fn wire_fds(r: i32, w: i32, parent: libc::pid_t) -> io::Result<()> {
    // SAFETY: plain fd and process calls; see `start`.
    unsafe {
        // copies above 4 first, so `r` or `w` being 3 or 4 cannot be overwritten before it is copied
        let (a, b) = (libc::fcntl(r, libc::F_DUPFD, 10), libc::fcntl(w, libc::F_DUPFD, 10));
        if a < 0 || b < 0 || libc::dup2(a, 3) < 0 || libc::dup2(b, 4) < 0 {
            return Err(io::Error::last_os_error());
        }
        libc::close(a);
        libc::close(b);
        #[cfg(target_os = "linux")]
        {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) < 0 {
                return Err(io::Error::last_os_error());
            }
            // the parent may have ended between the fork and the `prctl`: then no signal comes
            if libc::getppid() != parent {
                libc::_exit(1);
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = parent;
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

/// Stop a started Chrome and its helpers: SIGTERM to its process group (`launch` makes it a group of its own), which
/// Chrome answers by closing cleanly; then, after up to 2 s, SIGKILL to the group while any member remains. The
/// leader reaped and no member left, the group id may be anyone's: then nothing more is sent.
pub fn stop(child: &mut Child) {
    let group = -(child.id() as libc::pid_t);
    // SAFETY: kill(2) takes no pointers. The leader is not reaped yet, so the group is still its own.
    unsafe { libc::kill(group, libc::SIGTERM) };
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut reaped = false;
    while Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            reaped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // SAFETY: as above. A group id is not reused while any member of the group lives, so with one left (signal 0
    // tells) the group is still Chrome's.
    unsafe {
        if !reaped || libc::kill(group, 0) == 0 {
            libc::kill(group, libc::SIGKILL);
        }
    }
    let _ = child.wait();
}
