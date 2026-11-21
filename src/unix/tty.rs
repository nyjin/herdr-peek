//! The terminal on POSIX: the pane's size (`TIOCGWINSZ`), and stdin read without echo for a secret.
use crate::base::geom::Geometry;
use std::io::{self, BufRead, Write};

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
