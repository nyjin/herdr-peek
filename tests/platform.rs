//! The portable and unix adapters behind `base::platform`'s traits: the command opener, the file lock and the herdr
//! socket check; and the local time every `System` shares.
use peek::base::platform::Opener;
use peek::portable::opener::CommandOpener;
use std::path::Path;
use std::time::{Duration, Instant};

#[test]
fn opener_appends_the_target() {
    let dir = tempfile::tempdir().unwrap();
    let (simple, out) = (dir.path().join("fake_open.sh"), dir.path().join("opened.txt"));
    std::fs::write(&simple, format!("printf '%s|' \"$@\" > '{}'\n", out.display())).unwrap();
    let words = vec!["sh".to_string(), simple.display().to_string(), "--new-window".into()];
    let opener = CommandOpener::new(words.clone());
    // the target is one more argument, spaces and all
    let mut expected = words;
    expected.push("https://example.com/a b".into());
    assert_eq!(opener.argv("https://example.com/a b"), expected);
    opener.open("https://example.com/a b").unwrap();
    // the opener waits for the command, as `peek link` did
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "--new-window|https://example.com/a b|");
    assert_eq!(CommandOpener::new(vec!["open".into()]).argv("/tmp/x.html"), ["open", "/tmp/x.html"]);
}

#[test]
fn a_command_that_fails_is_a_failed_open() {
    // `sh -c 'exit 3' <target>`: the target is the script's `$0`, and the exit status reaches the caller
    let opener = CommandOpener::new(vec!["sh".into(), "-c".into(), "exit 3".into()]);
    let err = opener.open("https://example.com").unwrap_err().to_string();
    assert!(err.contains("sh") && err.contains('3'), "{err}");
    assert!(CommandOpener::new(vec!["true".into()]).open("x").is_ok());
}

#[test]
fn local_time_is_a_calendar_time() {
    let t = peek::base::time::local_time();
    assert!(t.year >= 2026 && (1..=12).contains(&t.month) && (1..=31).contains(&t.day), "{t:?}");
    assert!(t.hour < 24 && t.minute < 60 && t.second < 61, "{t:?}");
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
    // released with its descriptor; a child another test forks at that moment holds a copy until it execs (the
    // descriptor is close-on-exec), so give it a moment
    let deadline = Instant::now() + Duration::from_secs(2);
    while try_lock(&path).unwrap().is_none() {
        assert!(Instant::now() < deadline, "the lock is free once its holder lets go");
        std::thread::sleep(Duration::from_millis(10));
    }
    let sock = dir.path().join("herdr.sock");
    assert!(!socket::answers(&sock));
    let _listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    assert!(socket::answers(&sock));
    assert!(!socket::answers(Path::new("/nonexistent/herdr.sock")));
}

#[cfg(unix)]
#[test]
fn shm_stash_and_discard() {
    // one test for every stash: each transport names its objects from 1, so two tests at once would collide
    use peek::base::platform::{ImageTransport, Payload};
    use peek::unix::shm::ShmTransport;
    use std::ffi::CString;
    let shm = ShmTransport::new();
    let payload = shm
        .stash(4, 2, &mut |buf: &mut [u8]| {
            assert_eq!(buf.len(), 4 * 2 * 4, "w x h RGBA");
            for (i, b) in buf.iter_mut().enumerate() {
                *b = i as u8;
            }
        })
        .expect("stashed");
    let Payload::Shm { name, w, h } = &payload else { panic!("a POSIX shm payload") };
    assert_eq!((*w, *h), (4, 2));
    assert!(name.starts_with(&format!("/pk{}_", std::process::id())), "{name}");
    // the terminal would open it by name and read the pixels: RGB, the fill's alpha dropped (w x h x 3 bytes)
    let read = read_shm(name, 24);
    let want: Vec<u8> = (0..8u8).flat_map(|px| [px * 4, px * 4 + 1, px * 4 + 2]).collect();
    assert_eq!(read, want);
    let c = CString::new(name.as_str()).unwrap();
    // CoreGraphics draws RGBA; what is stashed is the three colour bytes of each pixel
    let packed = shm.stash(2, 1, &mut |buf: &mut [u8]| buf.copy_from_slice(&[1, 2, 3, 255, 4, 5, 6, 255])).unwrap();
    let Payload::Shm { name: packed_name, .. } = &packed else { panic!("a POSIX shm payload") };
    assert_eq!(read_shm(packed_name, 6), vec![1, 2, 3, 4, 5, 6]);
    shm.discard(&packed);
    // each stash has its own name
    let second = shm.stash(1, 1, &mut |_| {}).unwrap();
    assert_ne!(&second, &payload);
    shm.discard(&payload);
    shm.discard(&second);
    // a buffer that cannot be mapped (no bytes) says why, as the capture log did, and leaves no object behind
    let err = shm.stash(0, 0, &mut |_| {}).unwrap_err();
    assert!(err.starts_with(&format!("mapping /pk{}_", std::process::id())) && err.ends_with(" failed"), "{err}");
    let name = err.trim_start_matches("mapping ").trim_end_matches(" failed");
    let c0 = CString::new(name).unwrap();
    // SAFETY: shm_open of a name that should not exist.
    assert!(unsafe { libc::shm_open(c0.as_ptr(), libc::O_RDONLY, 0) } < 0, "unlinked after the failure");
    // SAFETY: shm_open of a name that should be gone.
    let gone = unsafe { libc::shm_open(c.as_ptr(), libc::O_RDONLY, 0) };
    assert!(gone < 0, "discard unlinks the object");
}

/// The first `len` bytes of the POSIX shared memory object `name`, as the terminal reads them.
#[cfg(unix)]
fn read_shm(name: &str, len: usize) -> Vec<u8> {
    use std::ffi::CString;
    let c = CString::new(name).unwrap();
    // SAFETY: open, map, read and unmap an object the caller made, of at least `len` bytes.
    unsafe {
        let fd = libc::shm_open(c.as_ptr(), libc::O_RDONLY, 0);
        assert!(fd >= 0, "the object exists");
        let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, fd, 0);
        libc::close(fd);
        assert_ne!(p, libc::MAP_FAILED);
        let bytes = std::slice::from_raw_parts(p as *const u8, len).to_vec();
        libc::munmap(p, len);
        bytes
    }
}
