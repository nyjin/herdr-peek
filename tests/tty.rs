//! The pane's size from the terminal, and stdin read whole.
#![cfg(unix)]
use peek::base::platform::Tty;
use peek::unix::tty::{geometry, UnixTty};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn geometry_without_pixels_falls_back() {
    // under cargo test stdout is not a terminal: no size at all
    let g = geometry();
    assert_eq!((g.cell_w, g.cell_h), (8, 18));
    assert!(g.cols > 0 && g.rows > 0);
}

/// A burst longer than one read reaches the next read at once, not with the next input: nothing holds its tail where
/// `poll` cannot see it. The reader is this test run again with `$PEEK_TTY_CHILD` set, reading its stdin, a pipe.
#[test]
fn a_long_burst_is_read_without_waiting_for_more_input() {
    if std::env::var_os("PEEK_TTY_CHILD").is_some() {
        let tty = UnixTty::new("");
        let mut got = 0;
        while got < 6000 {
            let bytes = tty.read(500);
            if bytes.is_empty() {
                break;
            }
            got += bytes.len();
        }
        eprintln!("read {got}");
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_long_burst_is_read_without_waiting_for_more_input", "--nocapture"])
        .env("PEEK_TTY_CHILD", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(&[b'x'; 6000]).unwrap();
    let out = child.wait_with_output().unwrap();
    drop(stdin);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("read 6000"), "the child read the whole burst: {err:?}");
}
