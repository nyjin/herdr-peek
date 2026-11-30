//! `peek watch`: the background process behind select to open, one per herdr server. Rules: the design's "Select to
//! open".
//!
//! herdr gives plugins no selection event, but `copy_on_select` puts a selection on the clipboard. The watcher
//! looks at the clipboard's change id every 150 ms and, after a change, hands the text to the select handler it
//! was given (`cli::link::run_select`). The text stays in memory: only opened paths and errors reach `watch.log`.
//!
//! herdr reads a plugin command's stdout and stderr to the end, so the watcher is started with both on
//! `/dev/null`, in a process group of its own, by `peek watch --spawn`; that returns at once, from a `[[startup]]`
//! hook or from any other peek run that finds no watcher (`ensure_running`). herdr runs startup hooks only when its
//! server starts, not after an install or an update, so the `pane.focused` hook (`peek watch --ensure`) is that run
//! too. It exits when the server's socket stops answering, or when the peek binary is replaced (the next pane focus
//! or peek run starts the new one).
use crate::base::platform::ClipboardWatcher;
use crate::services::state;
use crate::unix::{lock::try_lock, socket};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TICK: Duration = Duration::from_millis(150);
/// How often the watcher checks the server and its binary; `$PEEK_WATCH_CHECK_MS` (tests) shortens it.
const CHECK_EVERY: Duration = Duration::from_secs(5);
/// Failed socket checks in a row before the watcher decides the server is gone.
const MISSES: u32 = 2;

/// Tells a clipboard change from the previous look; what was there when it started does not count. `Err`: the
/// clipboard can no longer be seen (`ClipboardWatcher::change_id`).
pub struct Poll {
    last: u64,
}

impl Poll {
    pub fn new(clip: &dyn ClipboardWatcher) -> Result<Self, String> {
        Ok(Poll { last: clip.change_id()? })
    }

    pub fn changed(&mut self, clip: &dyn ClipboardWatcher) -> Result<bool, String> {
        let now = clip.change_id()?;
        let changed = now != self.last;
        self.last = now;
        Ok(changed)
    }
}

/// The text to look for a path in, once per clipboard change: always looks at the change id (so a change is used up
/// even when nothing reads it), then reads the text only when something changed, `enabled` is on and the change is
/// not peek's own copy. `Err`: the clipboard can no longer be seen.
pub fn selected_text(poll: &mut Poll, clip: &dyn ClipboardWatcher, enabled: bool) -> Result<Option<String>, String> {
    if !poll.changed(clip)? || !enabled || clip.is_peek_copy() {
        return Ok(None);
    }
    Ok(clip.text())
}

/// Runs until the herdr server behind `$HERDR_SOCKET_PATH` goes away, handing each selection to `on_select`, which
/// returns what it opened. The clipboard is built (`build`) only once this watcher holds the server's lock: one that
/// loses the race to start builds nothing (on WSL, no PowerShell host). Returns at once when another watcher holds
/// the lock, and, saying why in the log, when the clipboard cannot be built or can no longer be seen.
pub fn run(
    build: impl FnOnce() -> Result<Box<dyn ClipboardWatcher>, String>,
    mut on_select: impl FnMut(&str) -> io::Result<Option<String>>,
) -> io::Result<()> {
    let socket = socket_path().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "HERDR_SOCKET_PATH is not set: peek watch runs under herdr")
    })?;
    let Some(_lock) = try_lock(&lock_path(&socket))? else { return Ok(()) };
    let exe = std::env::current_exe()?;
    let built = modified(&exe);
    // the log is started afresh only once the clipboard is built (or could not be): until then it still ends in the
    // last watcher's line, which turning select to open on reads (`unavailable_reason`)
    let clip = match build() {
        Ok(clip) => clip,
        Err(why) => {
            Log::open().unseen(&why);
            return Ok(());
        }
    };
    let clip = &*clip;
    let mut log = Log::open();
    log.line("started");

    let every = std::env::var("PEEK_WATCH_CHECK_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(CHECK_EVERY, Duration::from_millis);
    let mut poll = match Poll::new(clip) {
        Ok(poll) => poll,
        Err(why) => {
            log.unseen(&why);
            return Ok(());
        }
    };
    let mut misses = 0;
    let mut next_check = Instant::now() + every;
    loop {
        thread::sleep(TICK);
        let selected = match selected_text(&mut poll, clip, state::select_enabled()) {
            Ok(selected) => selected,
            Err(why) => {
                log.unseen(&why);
                return Ok(());
            }
        };
        if let Some(text) = selected {
            let seen = Instant::now();
            match on_select(&text) {
                Ok(Some(opened)) => log.line(&format!("opened {opened} ({} ms)", seen.elapsed().as_millis())),
                Ok(None) => {}
                Err(e) => log.line(&format!("error: {e}")),
            }
        }
        if Instant::now() >= next_check {
            next_check = Instant::now() + every;
            misses = if socket::answers(&socket) { 0 } else { misses + 1 };
            if misses >= MISSES {
                log.line("herdr server gone; exiting");
                return Ok(());
            }
            if modified(&exe) != built {
                log.line("peek binary replaced; exiting");
                return Ok(());
            }
        }
    }
}

/// The watcher cannot run here (no clipboard to watch, or one that cannot be reached): why, in a fresh `watch.log`,
/// since a watcher runs detached and its stderr goes nowhere.
pub fn unavailable(why: &str) {
    Log::open().unseen(why);
}

/// Why the last watcher could not see the clipboard, when `watch.log`'s text `log` ends with that (`Log::unseen`'s
/// line); `None` when it ends otherwise (a watcher started, or left for another reason) or is empty.
pub fn unavailable_reason(log: &str) -> Option<&str> {
    let last = log.lines().rev().find(|l| !l.trim().is_empty())?;
    let (_, text) = last.split_once(' ')?;
    text.strip_prefix(UNSEEN_HEAD)?.strip_suffix(UNSEEN_TAIL)
}

/// The text of this machine's `watch.log` (empty when there is none).
pub fn last_log() -> String {
    fs::read_to_string(state::state_dir().join("watch.log")).unwrap_or_default()
}

/// The line `Log::unseen` writes, around its reason.
const UNSEEN_HEAD: &str = "clipboard unavailable: ";
const UNSEEN_TAIL: &str = "; exiting";

/// Starts the watcher detached (stdin, stdout and stderr on `/dev/null`, its own process group) and returns; starts
/// nothing where the session has no clipboard to watch (`compose::watcher_available`).
pub fn spawn() -> io::Result<()> {
    if !crate::compose::watcher_available() {
        return Ok(());
    }
    Command::new(std::env::current_exe()?)
        .arg("watch")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|_| ())
}

/// Starts a watcher for this herdr server when none runs. Through `peek watch --spawn`, which returns at once, so
/// the watcher is no child of a long-lived caller. Does nothing outside herdr, or where the session has no clipboard
/// to watch (`compose::watcher_available`); failures are ignored.
pub fn ensure_running() {
    if !crate::compose::watcher_available() {
        return;
    }
    let Some(socket) = socket_path() else { return };
    // Free lock: no watcher. Let go of it at once; the new watcher takes it (and of two racing, one exits).
    if !matches!(try_lock(&lock_path(&socket)), Ok(Some(_))) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let _ = Command::new(exe)
        .args(["watch", "--spawn"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn socket_path() -> Option<PathBuf> {
    std::env::var_os("HERDR_SOCKET_PATH").filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// `<state dir>/watch-<hash of the socket path>.lock`: one watcher per herdr server.
pub fn lock_path(socket: &Path) -> PathBuf {
    let hash = Sha256::digest(socket.as_os_str().as_encoded_bytes());
    let hex: String = hash.iter().take(6).map(|b| format!("{b:02x}")).collect();
    state::state_dir().join(format!("watch-{hex}.lock"))
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// `<state dir>/watch.log`, started afresh by each watcher. Never holds clipboard text, only what was opened.
struct Log(Option<File>);

impl Log {
    fn open() -> Self {
        let dir = state::state_dir();
        let _ = fs::create_dir_all(&dir);
        Log(File::create(dir.join("watch.log")).ok())
    }

    /// The clipboard can no longer be seen, and the watcher leaves.
    fn unseen(&mut self, why: &str) {
        self.line(&format!("{UNSEEN_HEAD}{why}{UNSEEN_TAIL}"));
    }

    fn line(&mut self, text: &str) {
        let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        if let Some(file) = &mut self.0 {
            let _ = writeln!(file, "{ms} {text}");
        }
    }
}
