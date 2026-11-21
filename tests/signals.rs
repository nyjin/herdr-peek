//! A signal always ends the viewer (Task 8 ruling A): SIGINT, SIGTERM and SIGHUP set a flag the input thread turns
//! into a clean quit, and if the process is still there 500 ms later (its input thread or main loop stuck), a
//! fallback restores the terminal mode, writes the quit sequence and exits with 128 + the signal number.
//!
//! The stuck process is this test binary run again for the same test with `$PEEK_SIGNAL_CHILD` set: a test that sees
//! it acts as the child instead (`stuck_child`). The child makes the `UnixTty`, says "ready" on stderr and sleeps,
//! with nothing reading the flag.
#![cfg(unix)]
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const LEAVE: &str = "<the quit sequence>";
const CHILD: &str = "PEEK_SIGNAL_CHILD";

/// When this run is a child, be it and never return. `full` first fills stdout, which nobody reads, so a write to it
/// blocks.
fn stuck_child() {
    let Some(how) = std::env::var_os(CHILD) else { return };
    let _tty = peek::unix::tty::UnixTty::new(LEAVE);
    if how == "full" {
        let chunk = [b'x'; 4096];
        // SAFETY: fcntl(2) and write(2) on fd 1 with buffers on the stack.
        unsafe {
            let flags = libc::fcntl(1, libc::F_GETFL);
            libc::fcntl(1, libc::F_SETFL, flags | libc::O_NONBLOCK);
            while libc::write(1, chunk.as_ptr() as *const libc::c_void, chunk.len()) > 0 {}
            while libc::write(1, chunk.as_ptr() as *const libc::c_void, 1) > 0 {}
            libc::fcntl(1, libc::F_SETFL, flags);
        }
    }
    eprintln!("ready");
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

/// Run `test` again as a stuck child (`how`), send it `signal` once it is ready, and return how long it took to end
/// (`None` past 3 s, when it is killed) and the child, whose stdout is still unread.
fn signal_a_stuck_child(test: &str, how: &str, signal: libc::c_int) -> (Duration, Option<ExitStatus>, Child) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(CHILD, how)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut err = BufReader::new(child.stderr.take().unwrap());
    let mut line = String::new();
    while !line.contains("ready") {
        line.clear();
        assert!(err.read_line(&mut line).unwrap() > 0, "the child ended before it was ready");
    }
    let t0 = Instant::now();
    // SAFETY: kill(2) on our own child's pid.
    unsafe { libc::kill(child.id() as libc::pid_t, signal) };
    let deadline = t0 + Duration::from_secs(3);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    (t0.elapsed(), status, child)
}

#[test]
fn a_signal_ends_a_stuck_viewer_within_half_a_second() {
    stuck_child();
    for (signal, name) in [(libc::SIGTERM, "SIGTERM"), (libc::SIGINT, "SIGINT"), (libc::SIGHUP, "SIGHUP")] {
        let (elapsed, status, mut child) =
            signal_a_stuck_child("a_signal_ends_a_stuck_viewer_within_half_a_second", "stuck", signal);
        let code = status.and_then(|s| s.code());
        assert_eq!(code, Some(128 + signal), "{name}: the fallback exits with 128 + the signal (took {elapsed:?})");
        assert!(elapsed >= Duration::from_millis(450), "{name}: the clean quit gets its 500 ms first ({elapsed:?})");
        assert!(elapsed < Duration::from_millis(1500), "{name}: and not much more ({elapsed:?})");
        let mut out = String::new();
        let _ = child.stdout.take().unwrap().read_to_string(&mut out);
        assert!(out.contains(LEAVE), "{name}: the fallback writes the quit sequence: {out:?}");
    }
}

#[test]
fn a_full_pane_does_not_keep_the_fallback_alive() {
    stuck_child();
    let (elapsed, status, _child) =
        signal_a_stuck_child("a_full_pane_does_not_keep_the_fallback_alive", "full", libc::SIGTERM);
    let alarm = status.and_then(|s| s.signal());
    assert_eq!(alarm, Some(libc::SIGALRM), "the blocked write ends by the alarm (took {elapsed:?}, {status:?})");
    assert!(elapsed < Duration::from_millis(2500), "a second after the fallback starts ({elapsed:?})");
}
