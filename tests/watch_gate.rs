//! Select to open's watcher is started only where the composition table gives one (`compose::watcher_available`):
//! `cli::watch::ensure_running` runs `<current exe> watch --spawn`, and here the current exe is this test binary, so
//! a start is recorded rather than run. Over SSH (no watcher in the table) nothing is started; locally one is. Without
//! the test harness: the re-entry needs this binary's own `main`, and the test sets the environment `ensure_running`
//! reads. A watcher that loses the race for the server's lock builds no clipboard.
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("watch") {
        let record = std::env::var("GATE_RECORD").expect("GATE_RECORD");
        let mut line = args.join(" ");
        line.push('\n');
        let old = std::fs::read_to_string(&record).unwrap_or_default();
        std::fs::write(&record, old + &line).unwrap();
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("started");
    std::env::set_var("PEEK_STATE_DIR", dir.path().join("state"));
    std::env::set_var("HERDR_SOCKET_PATH", dir.path().join("herdr.sock"));
    std::env::set_var("GATE_RECORD", &record);
    std::fs::create_dir_all(dir.path().join("state")).unwrap();

    std::env::set_var("PEEK_ACCESS", "ssh");
    peek::cli::watch::ensure_running();
    assert!(!Path::new(&record).exists(), "over SSH no watcher is started");
    println!("test ensure_running_starts_no_watcher_without_one ... ok");

    // the control: where the table has a watcher, the same call starts one
    std::env::set_var("PEEK_ACCESS", "local");
    peek::cli::watch::ensure_running();
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "watch --spawn\n");
    println!("test ensure_running_starts_a_watcher_where_there_is_one ... ok");

    // a watcher that loses the race to start builds no clipboard (on WSL that is a PowerShell host)
    let socket = dir.path().join("herdr.sock");
    let _held = peek::unix::lock::try_lock(&peek::cli::watch::lock_path(&socket)).unwrap().expect("the lock");
    // while a watcher holds the lock, the check every pane focus makes (`peek watch --ensure`) starts none; and one
    // that names no peek (from a version before takeovers) is not waited for, or every pane focus would wait
    let asked = std::time::Instant::now();
    peek::cli::watch::ensure_running();
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "watch --spawn\n", "no second start");
    // under the 2 s a takeover waits, with room for a slow test machine
    assert!(asked.elapsed() < std::time::Duration::from_millis(1500), "waited {:?}", asked.elapsed());
    println!("test ensure_running_starts_none_while_a_watcher_runs ... ok");

    let mut built = false;
    let ran = peek::cli::watch::run(
        || {
            built = true;
            Err("not to be built".to_string())
        },
        |_| Ok(None),
    );
    assert!(ran.is_ok(), "{ran:?}");
    assert!(!built, "the clipboard is built only after the lock is held");
    println!("test a_watcher_that_loses_the_race_builds_nothing ... ok");
    drop(_held);

    // while a watcher builds its clipboard (seconds, for an X server that cannot be reached), `watch.log` still ends
    // in the last watcher's line, which `peek action select-to-open` reads at that moment
    let log = dir.path().join("state").join("watch.log");
    let previous = "1700000000000 clipboard unavailable: select to open is not available here: no display; exiting\n";
    std::fs::write(&log, previous).unwrap();
    let mut seen = String::new();
    let ran = peek::cli::watch::run(
        || {
            seen = std::fs::read_to_string(&log).unwrap_or_default();
            Err("still no display".to_string())
        },
        |_| Ok(None),
    );
    assert!(ran.is_ok(), "{ran:?}");
    assert_eq!(seen, previous, "the log is kept until the clipboard is built");
    let after = std::fs::read_to_string(&log).unwrap();
    assert!(after.contains("clipboard unavailable: still no display; exiting"), "{after}");
    assert_eq!(after.lines().count(), 1, "then started afresh: {after}");
    println!("test the_last_log_stays_while_the_clipboard_is_built ... ok");

    // an update leaves the old installation's watcher running: it names the peek it runs, stays when that peek asks,
    // and leaves once another peek has put its own name there (`ensure_running` from the new installation)
    let server = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let owner = peek::cli::watch::owner_path(&socket);
    // the run above named this peek too: gone, so that the name below is the new watcher's, written once it holds the
    // lock
    std::fs::remove_file(&owner).unwrap();
    let watcher = std::thread::spawn(|| peek::cli::watch::run(|| Ok(Box::new(Still)), |_| Ok(None)));
    let me = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    let named = std::time::Instant::now();
    while std::fs::read(&owner).ok().as_deref() != Some(me.as_os_str().as_encoded_bytes()) {
        assert!(named.elapsed() < std::time::Duration::from_secs(5), "the watcher names no peek: {owner:?}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    peek::cli::watch::ensure_running();
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!watcher.is_finished(), "its own peek leaves the watcher running");
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "watch --spawn\n", "and starts none");
    println!("test ensure_running_leaves_its_own_peeks_watcher ... ok");

    std::fs::write(&owner, "/another/installation/peek").unwrap();
    let asked = std::time::Instant::now();
    while !watcher.is_finished() {
        assert!(asked.elapsed() < std::time::Duration::from_secs(3), "the watcher did not leave");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(watcher.join().unwrap().is_ok());
    let left = std::fs::read_to_string(&log).unwrap();
    assert!(left.contains("another peek takes over"), "{left}");
    drop(server);
    println!("test a_watcher_leaves_when_another_peek_takes_it_over ... ok");
    println!("\ntest result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out");
}

/// A clipboard nobody writes to.
struct Still;

impl peek::base::platform::ClipboardWatcher for Still {
    fn change_id(&self) -> Result<u64, String> {
        Ok(0)
    }
    fn marker(&self) -> Option<String> {
        None
    }
    fn text(&self) -> Option<String> {
        None
    }
    fn is_peek_copy(&self) -> bool {
        false
    }
}
