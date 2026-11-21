//! The portable and unix adapters behind `base::platform`'s traits: the opener and its `$PEEK_OPEN`, the file lock
//! and the herdr socket check.
use peek::base::platform::Opener;
use peek::portable::opener::CommandOpener;
use std::path::Path;
use std::time::{Duration, Instant};

#[test]
fn opener_honours_peek_open() {
    let dir = tempfile::tempdir().unwrap();
    // `$PEEK_OPEN` is split on whitespace, so the fake's path has none (a temp dir's name has none either)
    let (simple, out) = (dir.path().join("fake_open.sh"), dir.path().join("opened.txt"));
    std::fs::write(&simple, format!("printf '%s|' \"$@\" > '{}'\n", out.display())).unwrap();
    let opener = CommandOpener::new(Some(format!("sh {} --new-window", simple.display())));
    assert_eq!(
        opener.argv("https://example.com/a b"),
        vec!["sh".to_string(), simple.display().to_string(), "--new-window".into(), "https://example.com/a b".into()]
    );
    opener.open("https://example.com/a b").unwrap();
    // the opener waits for the command, as `peek link` did
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "--new-window|https://example.com/a b|");
    // empty or unset: the system's opener
    let system = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    for unset in [None, Some("  ".to_string())] {
        assert_eq!(CommandOpener::new(unset).argv("/tmp/x.html"), vec![system.to_string(), "/tmp/x.html".into()]);
    }
}

#[cfg(unix)]
#[test]
fn source_lock_serialises_and_a_stale_one_is_taken_over() {
    use peek::unix::lock::SourceLock;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pane.lock");
    let held = SourceLock::take(&path);
    assert!(path.exists());
    // a second taker waits for it, then goes on without it rather than lose the click
    let t0 = Instant::now();
    let waited = SourceLock::take_within(&path, Duration::from_millis(200), Duration::from_secs(60));
    assert!(t0.elapsed() >= Duration::from_millis(200) && !waited.held());
    drop(held);
    assert!(!path.exists(), "dropping the lock removes its file");
    // a lock file older than the stale limit was left by a killed process: it is taken over
    std::fs::write(&path, "").unwrap();
    let taken = SourceLock::take_within(&path, Duration::from_millis(200), Duration::ZERO);
    assert!(taken.held());
}

#[cfg(unix)]
#[test]
fn try_lock_is_exclusive_and_the_socket_check_needs_a_listener() {
    use peek::unix::{lock::try_lock, socket};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub/watch.lock");
    let first = try_lock(&path).unwrap();
    assert!(first.is_some(), "a free lock is taken (its folder made)");
    assert!(try_lock(&path).unwrap().is_none(), "held: the second try gets nothing");
    drop(first);
    assert!(try_lock(&path).unwrap().is_some());
    let sock = dir.path().join("herdr.sock");
    assert!(!socket::answers(&sock));
    let _listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    assert!(socket::answers(&sock));
    assert!(!socket::answers(Path::new("/nonexistent/herdr.sock")));
}
