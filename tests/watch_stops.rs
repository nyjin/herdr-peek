//! The select-to-open watcher's loop (`cli::watch::run`) over a clipboard it can no longer see: a Windows clipboard
//! whose PowerShell host dies at every request (`tests/fixtures/wsl_fake_powershell.sh`). The watcher logs why, once,
//! and returns instead of spinning. A test binary of its own: `run` reads its server and state folder from the
//! environment, which this test sets.
#![cfg(unix)]

use peek::cli::watch;
use peek::wsl::clipboard::WinClipboard;
use peek::wsl::host::Host;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

#[test]
fn a_stopped_host_stops_the_watcher_and_says_why_once() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("select"), "on").unwrap();
    // the settings screen was shown: until then the watcher asks the clipboard nothing
    peek::services::state::mark_notice_shown(&state);
    std::env::set_var("PEEK_STATE_DIR", &state);
    std::env::set_var("HERDR_SOCKET_PATH", dir.path().join("herdr.sock"));

    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wsl_fake_powershell.sh");
    let mut fake = Command::new("sh");
    fake.arg(script).env("FAKE_DIR", dir.path()).env("FAKE_DIE", "1");
    let host = Arc::new(Mutex::new(Host::start(fake).unwrap()));
    let clip = WinClipboard::new(host, state.join("copy-mark"));

    let mut selections = 0;
    let ended = watch::run(|| Ok(Box::new(clip)), |_| {
        selections += 1;
        Ok(None)
    });
    assert!(ended.is_ok(), "{ended:?}");
    assert_eq!(selections, 0);
    let log = std::fs::read_to_string(state.join("watch.log")).unwrap();
    let stops: Vec<&str> = log.lines().filter(|l| l.contains("clipboard")).collect();
    assert_eq!(stops.len(), 1, "one line saying why: {log}");
    assert!(stops[0].contains("PowerShell host") && stops[0].contains("exiting"), "{log}");
}
