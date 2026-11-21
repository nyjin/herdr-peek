//! The terminal on POSIX: the pane's size (`TIOCGWINSZ`), raw mode as a guard, SIGWINCH, SIGINT and SIGTERM as
//! flags, stdin read with a timeout (`UnixTty`, the viewer's `Tty`), and stdin read without echo for a secret
//! (`NoEcho`, the second guard).
use crate::base::geom::Geometry;
use crate::base::platform::Tty;
use std::any::Any;
use std::io::{self, BufRead, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};

static WINCH: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_winch(_: libc::c_int) {
    WINCH.store(true, Ordering::SeqCst);
}

extern "C" fn on_stop(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

/// The viewer's terminal: stdin and stdout.
pub struct UnixTty {
    closed: AtomicBool,
}

impl UnixTty {
    /// Watches SIGWINCH, SIGINT and SIGTERM from now on: they set flags (`resized`, `interrupted`) instead of the
    /// default action, so the viewer quits through its own path and leaves the terminal as it found it.
    pub fn new() -> UnixTty {
        // SAFETY: the handlers only store to atomics, which is async-signal-safe.
        unsafe {
            libc::signal(libc::SIGWINCH, on_winch as *const () as libc::sighandler_t);
            libc::signal(libc::SIGINT, on_stop as *const () as libc::sighandler_t);
            libc::signal(libc::SIGTERM, on_stop as *const () as libc::sighandler_t);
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
        let mut buf = [0u8; 4096];
        match io::stdin().read(&mut buf) {
            Ok(0) | Err(_) => {
                self.closed.store(true, Ordering::SeqCst);
                Vec::new()
            }
            Ok(n) => buf[..n].to_vec(),
        }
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
