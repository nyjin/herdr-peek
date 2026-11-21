//! A signal always ends the viewer (Task 8 ruling A): SIGINT, SIGTERM and SIGHUP set a flag the input thread turns
//! into a clean quit, and if the process is still there 500 ms later (its input thread or main loop stuck), a
//! fallback writes the quit sequence, restores the terminal mode and exits with 128 + the signal number.
//!
//! The stuck process is this test binary run again as `stuck_child` (ignored unless `$PEEK_SIGNAL_CHILD` is set): it
//! makes the `UnixTty`, says "ready" and sleeps, with nothing reading the flag.
#![cfg(unix)]
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LEAVE: &str = "<the quit sequence>";

#[test]
#[ignore]
fn stuck_child() {
    if std::env::var_os("PEEK_SIGNAL_CHILD").is_none() {
        return;
    }
    let _tty = peek::unix::tty::UnixTty::new(LEAVE);
    println!("ready");
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

/// Run `stuck_child`, send it `signal` once it is ready, and return how long it took to exit, its exit code and what
/// it wrote after "ready".
fn signal_a_stuck_child(signal: libc::c_int) -> (Duration, Option<i32>, String) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "stuck_child", "--ignored", "--nocapture", "--test-threads=1"])
        .env("PEEK_SIGNAL_CHILD", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains("ready") {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0, "the child ended before it was ready");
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
    let elapsed = t0.elapsed();
    let mut rest = String::new();
    let _ = out.read_to_string(&mut rest);
    (elapsed, status.and_then(|s| s.code()), rest)
}

#[test]
fn a_signal_ends_a_stuck_viewer_within_half_a_second() {
    for (signal, name) in [(libc::SIGTERM, "SIGTERM"), (libc::SIGINT, "SIGINT"), (libc::SIGHUP, "SIGHUP")] {
        let (elapsed, code, rest) = signal_a_stuck_child(signal);
        assert_eq!(code, Some(128 + signal), "{name}: the fallback exits with 128 + the signal (took {elapsed:?})");
        assert!(elapsed >= Duration::from_millis(450), "{name}: the clean quit gets its 500 ms first ({elapsed:?})");
        assert!(elapsed < Duration::from_millis(1500), "{name}: and not much more ({elapsed:?})");
        assert!(rest.contains(LEAVE), "{name}: the fallback writes the quit sequence: {rest:?}");
    }
}
