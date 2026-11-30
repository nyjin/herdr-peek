//! `peek watch`: the background process behind select to open, one per herdr server. Rules: the design's "Select to
//! open".
//!
//! herdr gives plugins no selection event, but `copy_on_select` puts a selection on the clipboard. The watcher
//! looks at the clipboard's change id every 150 ms and, after a change, hands the text to the select handler it
//! was given (`cli::link::run_select`). It reads a change's text only after its type names show no "do not record"
//! marker, and drops it when the clipboard changed or gained a marker meanwhile (`selected_text`). While select to
//! open is off, and until its notice has been shown (`select_active`), it asks the clipboard nothing. The text stays
//! in memory: only opened paths and errors reach `watch.log`.
//!
//! herdr reads a plugin command's stdout and stderr to the end, so the watcher is started with both on
//! `/dev/null`, in a process group of its own, by `peek watch --spawn`; that returns at once, from a `[[startup]]`
//! hook or from any other peek run that finds no watcher (`ensure_running`). herdr runs startup hooks only when its
//! server starts, not after an install or an update, so the `pane.focused` hook (`peek watch --ensure`) is that run
//! too. It exits when the server's socket stops answering, or when the peek binary is replaced (the next pane focus
//! or peek run starts the new one). An update installs peek in a new folder and leaves the old installation, and its
//! watcher, running: the watcher names its peek in `watch-<hash>.owner` and exits when another peek has put its own
//! name there, and that peek starts its watcher (`ensure_running`).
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
/// How long a peek that asked another peek's watcher to leave waits for it before starting its own.
const TAKEOVER: Duration = Duration::from_secs(2);

/// Tells a clipboard change from the previous look; what was there when it started does not count. `Err`: the
/// clipboard can no longer be seen (`ClipboardWatcher::change_id`).
pub struct Poll {
    /// The change id of the last look; `None` until a look takes one, and again while select to open is off.
    last: Option<u64>,
    /// The last text handed out, for an adapter whose copies are offered again (`ClipboardWatcher::reoffers`).
    last_text: Option<String>,
}

impl Poll {
    /// A poll whose baseline is the clipboard now.
    pub fn new(clip: &dyn ClipboardWatcher) -> Result<Self, String> {
        Ok(Poll { last: Some(clip.change_id()?), last_text: None })
    }

    /// A poll with no baseline: its first look takes one, so nothing copied before it counts.
    pub fn paused() -> Self {
        Poll { last: None, last_text: None }
    }

    /// Whether the change id moved since the last look (the first look of a paused poll only takes the baseline).
    pub fn changed(&mut self, clip: &dyn ClipboardWatcher) -> Result<bool, String> {
        let now = clip.change_id()?;
        let changed = self.last.is_some_and(|last| last != now);
        self.last = Some(now);
        Ok(changed)
    }
}

/// The text to look for a path in, once per clipboard change, or `None`. The order is the privacy rule:
/// - while `enabled` is off, nothing is asked of the clipboard, and the baseline is dropped: turning select to open
///   on takes a fresh one, so what was copied meanwhile does not count;
/// - a change whose copy is marked "do not record" (`ClipboardWatcher::marker`) is skipped without its text being
///   read, and so is peek's own copy;
/// - after the read, the change id and the marker are looked at again: a copy that landed meanwhile, or a marker
///   that appeared, drops the text unused (the newer change is seen on the next look);
/// - where copies are offered again (`ClipboardWatcher::reoffers`), the text last used is no new selection.
///
/// `Err`: the clipboard can no longer be seen.
pub fn selected_text(poll: &mut Poll, clip: &dyn ClipboardWatcher, enabled: bool) -> Result<Option<String>, String> {
    if !enabled {
        poll.last = None;
        return Ok(None);
    }
    if !poll.changed(clip)? || clip.marker().is_some() || clip.is_peek_copy() {
        return Ok(None);
    }
    let Some(text) = clip.text() else { return Ok(None) };
    if Some(clip.change_id()?) != poll.last || clip.marker().is_some() {
        return Ok(None);
    }
    if clip.reoffers() {
        if poll.last_text.as_deref() == Some(text.as_str()) {
            return Ok(None);
        }
        poll.last_text = Some(text.clone());
    }
    Ok(Some(text))
}

/// Whether the watcher may read the clipboard, by state folder `dir`: select to open is on, and its notice (the
/// settings screen) has been shown (`cli::settings::first_run`). Until then it reads nothing.
pub fn select_active(dir: &Path) -> bool {
    state::select_enabled_in(dir) && state::notice_shown(dir)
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
    // named before anything else, so that a name an earlier watcher left does not send this one away
    let owner = owner_path(&socket);
    let me = this_peek();
    if let Some(me) = &me {
        let _ = name(&owner, me);
    }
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
    // the first look takes the baseline (nothing while select to open is off), so a copy made right after the start
    // counts
    let dir = state::state_dir();
    let mut poll = Poll::paused();
    if let Err(why) = selected_text(&mut poll, clip, select_active(&dir)) {
        log.unseen(&why);
        return Ok(());
    }
    let mut misses = 0;
    let mut next_check = Instant::now() + every;
    loop {
        thread::sleep(TICK);
        // a peek from another installation (an update's) asked for the watcher (`ensure_running`)
        if me.as_deref().is_some_and(|me| names_another(&owner, me)) {
            log.line("another peek takes over; exiting");
            return Ok(());
        }
        let selected = match selected_text(&mut poll, clip, select_active(&dir)) {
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

/// Starts a watcher for this herdr server when none runs, or when the one running is another peek's: an update
/// installs peek in a new folder and leaves the old installation's watcher running, so this peek asks it to leave
/// (its own name in `owner_path`) and starts its own once it has, waiting up to `TAKEOVER`. A watcher that names no
/// peek, from a version before takeovers, would never answer and is left alone. Through `peek watch --spawn`, which
/// returns at once, so the watcher is no child of a long-lived caller. Does nothing outside herdr, or where the
/// session has no clipboard to watch (`compose::watcher_available`); failures are ignored.
pub fn ensure_running() {
    if !crate::compose::watcher_available() {
        return;
    }
    let Some(socket) = socket_path() else { return };
    let lock = lock_path(&socket);
    if !free(&lock) {
        let (Some(me), owner) = (this_peek(), owner_path(&socket)) else { return };
        if !names_another(&owner, &me) || name(&owner, &me).is_err() {
            return;
        }
        let asked = Instant::now();
        while !free(&lock) {
            if asked.elapsed() > TAKEOVER {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let _ = Command::new(exe)
        .args(["watch", "--spawn"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Whether no watcher holds `lock`. Lets go of it at once: the new watcher takes it (and of two racing, one exits).
fn free(lock: &Path) -> bool {
    matches!(try_lock(lock), Ok(Some(_)))
}

/// This peek binary's path with its links resolved, as it names itself in `owner_path`.
fn this_peek() -> Option<PathBuf> {
    std::env::current_exe().and_then(fs::canonicalize).ok()
}

/// Whether `owner` names a peek other than `me`; not when it names none.
fn names_another(owner: &Path, me: &Path) -> bool {
    fs::read(owner).is_ok_and(|name| !name.is_empty() && name != me.as_os_str().as_encoded_bytes())
}

/// Writes `me` into `owner` whole (a file of its own renamed over it), so that a reader never sees half a name.
fn name(owner: &Path, me: &Path) -> io::Result<()> {
    let part = owner.with_extension(format!("owner.{}", std::process::id()));
    fs::write(&part, me.as_os_str().as_encoded_bytes())?;
    fs::rename(&part, owner)
}

fn socket_path() -> Option<PathBuf> {
    std::env::var_os("HERDR_SOCKET_PATH").filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// `<state dir>/watch-<hash of the socket path>.lock`: one watcher per herdr server.
pub fn lock_path(socket: &Path) -> PathBuf {
    server_file(socket, "lock")
}

/// `<state dir>/watch-<hash>.owner`: the path of the peek binary that runs the server's watcher, or of the one that
/// asked to take it over.
pub fn owner_path(socket: &Path) -> PathBuf {
    server_file(socket, "owner")
}

fn server_file(socket: &Path, ext: &str) -> PathBuf {
    let hash = Sha256::digest(socket.as_os_str().as_encoded_bytes());
    let hex: String = hash.iter().take(6).map(|b| format!("{b:02x}")).collect();
    state::state_dir().join(format!("watch-{hex}.{ext}"))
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
