//! The PowerShell host: one long-lived `powershell.exe` running `host.ps1` (shipped inside the binary), asked for the
//! Windows clipboard and settings one line at a time. A short-lived `powershell.exe` per request would cost 0.3–1 s
//! each, so one process serves them all.
//!
//! The protocol (`host.ps1` has the verbs): one request line goes out, one reply line comes back, `OK [value]` or
//! `ERR <message in base64>`; text and paths are UTF-8 in base64, so every line is ASCII. A line that is neither
//! (a warning PowerShell wrote to stdout after all) is skipped, so it cannot shift the replies after it.
//!
//! The host exiting (killed, Windows asleep) is met by starting it again, once: a request that finds it exited
//! restarts it and is sent again. A host that does not answer in time is ended, but the request is not sent again:
//! a hung clipboard call (another program holding the clipboard) would hang a fresh host the same way, and a second
//! wait would double the stall; the next request starts a fresh host instead. Either restart is earned back by a
//! reply from a host that was not just started for it, so a host that dies at every request stops (`stopped`: every
//! later request is an error), while one that served a while is restarted after each later exit.
use base64::Engine;
use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

/// The host's script, for `-EncodedCommand`.
pub const SCRIPT: &str = include_str!("host.ps1");

/// How long a reply may take: room for PowerShell's cold start and for a clipboard another program holds. A
/// process's first reply always has at least this long (`Running::fresh`), whatever `set_timeout` gave.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The command line that runs `SCRIPT` in `program` (`powershell.exe`). The script goes as `-EncodedCommand`
/// (UTF-16LE in base64), since stdin carries the requests; `-STA` because the Windows clipboard needs a
/// single-threaded apartment.
pub fn powershell(program: impl AsRef<OsStr>) -> Command {
    let utf16: Vec<u8> = SCRIPT.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut cmd = Command::new(program);
    cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-STA", "-EncodedCommand"])
        .arg(base64::engine::general_purpose::STANDARD.encode(utf16));
    cmd
}

/// A running host process: its stdin, and its reply lines as a reader thread passes them on.
struct Running {
    child: Child,
    stdin: ChildStdin,
    replies: Receiver<String>,
    /// No reply yet: the first carries PowerShell's start and its `Add-Type` compile, so it gets `TIMEOUT` at least.
    fresh: bool,
}

impl Running {
    fn spawn(cmd: &mut Command) -> io::Result<Running> {
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        let (Some(stdin), Some(stdout)) = (stdin, stdout) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("the PowerShell host has no pipes"));
        };
        let (tx, replies) = mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = Vec::new();
            while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                let reply = String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']).to_string();
                line.clear();
                if !is_reply(&reply) {
                    continue;
                }
                if tx.send(reply).is_err() {
                    break;
                }
            }
        });
        Ok(Running { child, stdin, replies, fresh: true })
    }

    /// Send `line`, wait for one reply.
    fn exchange(&mut self, line: &str, timeout: Duration) -> io::Result<String> {
        writeln!(self.stdin, "{line}")?;
        self.stdin.flush()?;
        let timeout = if self.fresh { timeout.max(TIMEOUT) } else { timeout };
        match self.replies.recv_timeout(timeout) {
            Ok(reply) => {
                self.fresh = false;
                Ok(reply)
            }
            Err(RecvTimeoutError::Timeout) => {
                let why = format!("the PowerShell host did not answer in {timeout:?}");
                Err(io::Error::new(io::ErrorKind::TimedOut, why))
            }
            Err(RecvTimeoutError::Disconnected) => {
                Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the PowerShell host exited"))
            }
        }
    }

    fn end(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The host, one per process (the watcher and each viewer start their own), shared by the clipboard and the system
/// values as `Arc<Mutex<Host>>`.
pub struct Host {
    cmd: Command,
    running: Option<Running>,
    /// A failed request may start the host again.
    may_restart: bool,
    timeout: Duration,
}

impl Host {
    /// Starts `cmd` (`powershell`, or a fake speaking the same protocol).
    pub fn start(mut cmd: Command) -> io::Result<Host> {
        let running = Running::spawn(&mut cmd)?;
        Ok(Host { cmd, running: Some(running), may_restart: true, timeout: TIMEOUT })
    }

    /// How long a reply may take before the host is taken for dead (10 s; the viewer's is shorter). A process's first
    /// reply has 10 s at least: it carries PowerShell's start.
    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    /// Send one request line; its reply line, without the line end. A host found exited is started again once and
    /// the request sent again; one that did not answer in time is ended, and the next request starts it (see the
    /// module).
    pub fn request(&mut self, line: &str) -> io::Result<String> {
        let first = match self.running.as_mut() {
            Some(running) => running.exchange(line, self.timeout),
            None => Err(io::Error::new(io::ErrorKind::NotConnected, "the PowerShell host is not running")),
        };
        let failed = match first {
            Ok(reply) => {
                self.may_restart = true;
                return Ok(reply);
            }
            Err(e) => e,
        };
        if let Some(running) = self.running.take() {
            running.end();
        }
        if failed.kind() == io::ErrorKind::TimedOut || !self.may_restart {
            return Err(failed);
        }
        self.may_restart = false;
        let mut running = Running::spawn(&mut self.cmd)?;
        let reply = running.exchange(line, self.timeout);
        match reply {
            Ok(_) => self.running = Some(running),
            Err(_) => running.end(),
        }
        reply
    }

    /// The host has ended and will not start again: every request is an error (see the module).
    pub fn stopped(&self) -> bool {
        self.running.is_none() && !self.may_restart
    }

    /// `request`, with the reply read: `OK value` gives the value (empty for a bare `OK`), `ERR` its message.
    pub fn call(&mut self, line: &str) -> Result<String, String> {
        let reply = self.request(line).map_err(|e| e.to_string())?;
        if reply == "OK" {
            return Ok(String::new());
        }
        if let Some(value) = reply.strip_prefix("OK ") {
            return Ok(value.to_string());
        }
        if let Some(message) = reply.strip_prefix("ERR ") {
            return Err(decode_text(message).unwrap_or_else(|| message.to_string()));
        }
        Err(format!("the PowerShell host answered {reply:?}"))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some(running) = self.running.take() {
            running.end();
        }
    }
}

/// A reply line: `OK`, `OK <value>` or `ERR <message>`.
fn is_reply(line: &str) -> bool {
    line == "OK" || line.starts_with("OK ") || line.starts_with("ERR ")
}

/// `text` as the protocol carries it: UTF-8 in base64.
pub fn encode_text(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text)
}

/// The text a base64 value carries; `None` when it is not base64 of UTF-8.
pub fn decode_text(b64: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok()?;
    String::from_utf8(bytes).ok()
}
