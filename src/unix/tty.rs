//! The terminal on POSIX: the pane's size (`TIOCGWINSZ`), raw mode as a guard, SIGWINCH as a flag, SIGINT, SIGTERM
//! and SIGHUP as a flag with a fallback, stdin read with a timeout (`UnixTty`, the viewer's `Tty`), and stdin read
//! without echo for a secret (`NoEcho`, the second guard).
use crate::base::geom::Geometry;
use crate::base::platform::Tty;
use std::any::Any;
use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

static WINCH: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
/// The last stopping signal's number, for the fallback's exit code.
static SIGNAL: AtomicI32 = AtomicI32::new(0);
/// The write end of the pipe that wakes the fallback thread (-1 without one).
static WAKE: AtomicI32 = AtomicI32::new(-1);
/// The terminal mode `raw` found, for the fallback.
static SAVED: OnceLock<libc::termios> = OnceLock::new();
/// What the viewer writes when it quits, for the fallback.
static LEAVE: OnceLock<Vec<u8>> = OnceLock::new();
/// How long the clean quit gets before the fallback ends the process.
const GRACE: Duration = Duration::from_millis(500);

extern "C" fn on_winch(_: libc::c_int) {
    WINCH.store(true, Ordering::SeqCst);
}

extern "C" fn on_stop(signal: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
    SIGNAL.store(signal, Ordering::SeqCst);
    let fd = WAKE.load(Ordering::SeqCst);
    if fd >= 0 {
        let byte = 1u8;
        // SAFETY: write(2) of one byte from the stack is async-signal-safe.
        unsafe { libc::write(fd, &byte as *const u8 as *const libc::c_void, 1) };
    }
}

/// Waits for a stopping signal (a byte on the pipe), gives the clean quit `GRACE`, then does what quitting does and
/// exits: the terminal mode found, the quit sequence, `_exit(128 + signal)`. It touches nothing the stuck threads may
/// hold (no Rust stdout, no allocation after the wait), so neither a stuck input thread nor a stuck main loop can stop
/// it. Nothing may block before `_exit`: a pane whose output is full blocks `write(1)`, so an alarm armed first ends
/// the process (SIGALRM's default action) if the writes have not finished a second later.
fn fallback(read_end: libc::c_int) {
    let mut byte = 0u8;
    loop {
        // SAFETY: read(2) of one byte into the stack.
        match unsafe { libc::read(read_end, &mut byte as *mut u8 as *mut libc::c_void, 1) } {
            1 => break,
            0 => return,
            _ => continue,
        }
    }
    std::thread::sleep(GRACE);
    // SAFETY: alarm(2), then tcsetattr(3) with the mode `raw` read, then write(2) of bytes that live as long as the
    // process, then _exit(2): no destructor, no atexit handler, no flush of a stdout another thread may hold.
    unsafe {
        libc::alarm(1);
        if let Some(t) = SAVED.get() {
            libc::tcsetattr(0, libc::TCSANOW, t);
        }
        if let Some(leave) = LEAVE.get() {
            let mut rest: &[u8] = leave;
            while !rest.is_empty() {
                let n = libc::write(1, rest.as_ptr() as *const libc::c_void, rest.len());
                if n <= 0 {
                    break;
                }
                rest = &rest[n as usize..];
            }
        }
        libc::_exit(128 + SIGNAL.load(Ordering::SeqCst));
    }
}

/// The viewer's terminal: stdin and stdout.
pub struct UnixTty {
    closed: AtomicBool,
}

impl UnixTty {
    /// Watches SIGWINCH, SIGINT, SIGTERM and SIGHUP from now on. They set flags (`resized`, `interrupted`) instead of
    /// the default action, so the viewer quits through its own path and leaves the terminal as it found it. A
    /// stopping signal also wakes the fallback, which ends the process `GRACE` later if it is still there: `leave` is
    /// what the viewer writes when it quits, and the fallback writes it too.
    pub fn new(leave: &str) -> UnixTty {
        let _ = LEAVE.set(leave.as_bytes().to_vec());
        let mut fds = [-1; 2];
        // SAFETY: pipe(2) into a two-element array, then fcntl(2) on the two descriptors it made: close-on-exec, so the
        // children the viewer starts (the opener, git, herdr) do not inherit them.
        if WAKE.load(Ordering::SeqCst) < 0 && unsafe { libc::pipe(fds.as_mut_ptr()) } == 0 {
            for fd in fds {
                unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
            }
            WAKE.store(fds[1], Ordering::SeqCst);
            let read_end = fds[0];
            std::thread::spawn(move || fallback(read_end));
        }
        // SAFETY: the handlers only store to atomics and write one byte to a pipe, which is async-signal-safe.
        unsafe {
            libc::signal(libc::SIGWINCH, on_winch as *const () as libc::sighandler_t);
            for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
                libc::signal(signal, on_stop as *const () as libc::sighandler_t);
            }
        }
        UnixTty { closed: AtomicBool::new(false) }
    }
}

/// Raw mode on stdin until dropped: restores the settings found.
struct Raw(Option<libc::termios>);

impl Drop for Raw {
    fn drop(&mut self) {
        if let Some(t) = &self.0 {
            // SAFETY: restores the settings read in `raw`.
            unsafe { libc::tcsetattr(0, libc::TCSANOW, t) };
        }
    }
}

impl Tty for UnixTty {
    fn raw(&self) -> Box<dyn Any + Send> {
        // SAFETY: termios calls on fd 0 with a zeroed struct that tcgetattr fills before use.
        let saved = unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(0, &mut t) == 0 {
                let saved = t;
                let _ = SAVED.set(saved);
                libc::cfmakeraw(&mut t);
                libc::tcsetattr(0, libc::TCSANOW, &t);
                Some(saved)
            } else {
                None
            }
        };
        Box::new(Raw(saved))
    }

    fn size(&self) -> Geometry {
        geometry()
    }

    fn pixel_size_known(&self) -> bool {
        pixel_size_known()
    }

    fn resized(&self) -> bool {
        WINCH.swap(false, Ordering::SeqCst)
    }

    fn interrupted(&self) -> bool {
        STOP.swap(false, Ordering::SeqCst)
    }

    fn read(&self, timeout_ms: u64) -> Vec<u8> {
        let mut pfd = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        // SAFETY: poll(2) on one pollfd this function owns.
        let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms.min(i32::MAX as u64) as i32) };
        if ready <= 0 {
            return Vec::new();
        }
        // fd 0 itself, not the buffered `io::stdin()`: a buffer would keep a long burst's tail (a mouse release, say)
        // where the next `poll` cannot see it.
        let mut buf = [0u8; 4096];
        // SAFETY: read(2) into a buffer this function owns, at most its length.
        let n = unsafe { libc::read(0, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n > 0 {
            return buf[..n as usize].to_vec();
        }
        let retry = matches!(io::Error::last_os_error().kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock);
        if n < 0 && retry {
            return Vec::new();
        }
        self.closed.store(true, Ordering::SeqCst);
        Vec::new()
    }

    fn closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }
}

/// The pane's cells and pixels from `TIOCGWINSZ`; without pixels, 8 x 18 px cells; without a size, 80 x 24.
pub fn geometry() -> Geometry {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0;
    let (cols, rows) = if ok && ws.ws_col > 0 && ws.ws_row > 0 { (ws.ws_col, ws.ws_row) } else { (80, 24) };
    let (cell_w, cell_h) = if ok && ws.ws_xpixel > 0 && ws.ws_ypixel > 0 {
        (ws.ws_xpixel as u32 / cols as u32, ws.ws_ypixel as u32 / rows as u32)
    } else {
        (8, 18)
    };
    Geometry { cols, rows, cell_w: cell_w.max(1), cell_h: cell_h.max(1) }
}

/// Whether the pane reports its size in pixels yet. herdr sends it a moment after the pane starts; until then
/// `geometry` falls back to 8 x 18 px cells.
pub fn pixel_size_known() -> bool {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    (unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0) && ws.ws_xpixel > 0 && ws.ws_ypixel > 0
}

/// One secret line from stdin after a prompt on stderr; without echo when stdin is a terminal.
pub fn read_secret(prompt: &str) -> io::Result<String> {
    eprint!("{prompt}");
    io::stderr().flush()?;
    let quiet = NoEcho::on_stdin();
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    if quiet.is_some() {
        eprintln!();
    }
    Ok(line.trim().to_string())
}

/// Terminal echo off on stdin until dropped.
pub struct NoEcho(libc::termios);

impl NoEcho {
    pub fn on_stdin() -> Option<NoEcho> {
        // SAFETY: termios calls on fd 0 with a zeroed struct that tcgetattr fills before use.
        unsafe {
            if libc::isatty(0) != 1 {
                return None;
            }
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(0, &mut t) != 0 {
                return None;
            }
            let saved = t;
            t.c_lflag &= !libc::ECHO;
            libc::tcsetattr(0, libc::TCSANOW, &t);
            Some(NoEcho(saved))
        }
    }
}

impl Drop for NoEcho {
    fn drop(&mut self) {
        // SAFETY: restores the settings read in `on_stdin`.
        unsafe {
            libc::tcsetattr(0, libc::TCSANOW, &self.0);
        }
    }
}
