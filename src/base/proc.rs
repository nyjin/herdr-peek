//! Child processes that must not hang the caller.
use std::io;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// `cmd.output()` that gives up (and kills the process) after `timeout`. Used for herdr, git and Ghostty.
#[cfg(unix)]
pub fn output_within(cmd: &mut Command, timeout: Duration) -> io::Result<Output> {
    let child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let pid = child.id() as libc::pid_t;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    match rx.recv_timeout(timeout) {
        Ok(out) => out,
        Err(_) => {
            // SAFETY: kill(2) takes no pointers. Should the child have exited at this very moment, its pid is not
            // reused that fast.
            unsafe { libc::kill(pid, libc::SIGKILL) };
            Err(io::Error::new(io::ErrorKind::TimedOut, format!("{:?} did not finish in {timeout:?}", cmd.get_program())))
        }
    }
}
