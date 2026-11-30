//! The select-to-open watcher process: one per herdr server, gone with the server. macOS only (it reads the
//! pasteboard).
#![cfg(target_os = "macos")]
mod common;

use std::fs;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

fn watch(state: &Path, socket: &Path) -> Child {
    common::peek_command()
        .arg("watch")
        .env("PEEK_STATE_DIR", state)
        .env("HERDR_SOCKET_PATH", socket)
        .env("PEEK_WATCH_CHECK_MS", "200")
        .spawn()
        .unwrap()
}

fn exits_within(child: &mut Child, limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if child.try_wait().unwrap().is_some() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn one_watcher_per_server_and_it_leaves_with_the_server() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    fs::create_dir_all(&state).unwrap();
    // Off: the watcher must not read the clipboard of whoever runs the tests.
    fs::write(state.join("select"), "off").unwrap();
    let socket = tmp.path().join("s.sock");
    let server = UnixListener::bind(&socket).unwrap();

    let mut first = watch(&state, &socket);
    thread::sleep(Duration::from_millis(600));
    assert!(first.try_wait().unwrap().is_none(), "the first watcher should keep running");

    let mut second = watch(&state, &socket);
    assert!(exits_within(&mut second, Duration::from_secs(3)), "a second watcher for the same server should leave");

    drop(server);
    fs::remove_file(&socket).unwrap();
    let left = exits_within(&mut first, Duration::from_secs(5));
    if !left {
        let _ = first.kill();
    }
    assert!(left, "the watcher should leave once the server's socket stops answering");
    let log = fs::read_to_string(state.join("watch.log")).unwrap();
    assert!(log.contains("started") && log.contains("herdr server gone"), "{log}");
}

#[test]
fn ensure_starts_a_watcher_when_none_runs() {
    // `peek watch --ensure` runs on every pane focus (herdr-plugin.toml), since herdr runs `[[startup]]` only when its
    // server starts: after an install or a watcher that left, it is what starts one
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    fs::create_dir_all(&state).unwrap();
    // Off: the watcher must not read the clipboard of whoever runs the tests.
    fs::write(state.join("select"), "off").unwrap();
    // No server answers there: the watcher, detached and out of this test's reach, leaves on its own.
    let socket = tmp.path().join("s.sock");
    let out = common::peek_command()
        .args(["watch", "--ensure"])
        .env("PEEK_STATE_DIR", &state)
        .env("HERDR_SOCKET_PATH", &socket)
        .env("PEEK_WATCH_CHECK_MS", "200")
        .env("PEEK_ACCESS", "local")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let log = state.join("watch.log");
    let started = Instant::now();
    while !fs::read_to_string(&log).unwrap_or_default().contains("herdr server gone") {
        assert!(started.elapsed() < Duration::from_secs(5), "no watcher ran: {:?}", fs::read_to_string(&log));
        thread::sleep(Duration::from_millis(50));
    }
    let log = fs::read_to_string(&log).unwrap();
    assert!(log.contains("started"), "{log}");
}

#[test]
fn a_peek_from_another_installation_takes_the_watcher_over() {
    // `herdr plugin update` installs peek in a new folder and leaves the old installation, and its watcher, running:
    // the new peek's first run asks that watcher to leave and starts its own, so an update needs no herdr restart.
    // The same peek asking again changes nothing.
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    fs::create_dir_all(&state).unwrap();
    // Off: the watcher must not read the clipboard of whoever runs the tests.
    fs::write(state.join("select"), "off").unwrap();
    let socket = tmp.path().join("s.sock");
    let server = UnixListener::bind(&socket).unwrap();
    // two installations, reached through the temp folder's /var -> /private/var link
    let install = |name: &str| {
        let peek = tmp.path().join(name).join("peek");
        fs::create_dir_all(peek.parent().unwrap()).unwrap();
        fs::copy(common::PEEK, &peek).unwrap();
        peek
    };
    let (old, new) = (install("old"), install("new"));
    let peek = |exe: &Path| {
        let mut cmd = std::process::Command::new(exe);
        cmd.env("PEEK_STATE_DIR", &state)
            .env("HERDR_SOCKET_PATH", &socket)
            .env("PEEK_WATCH_CHECK_MS", "200")
            .env("PEEK_ACCESS", "local");
        cmd
    };
    let ensure = |exe: &Path| {
        let out = peek(exe).args(["watch", "--ensure"]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    let log = || fs::read_to_string(state.join("watch.log")).unwrap_or_default();
    let wait_for = |what: &str, done: &dyn Fn(&str) -> bool| {
        let started = Instant::now();
        while !done(&log()) {
            assert!(started.elapsed() < Duration::from_secs(5), "{what}: {}", log());
            thread::sleep(Duration::from_millis(50));
        }
    };

    let mut watcher = peek(&old).arg("watch").spawn().unwrap();
    wait_for("the old watcher starts", &|log| log.contains("started"));
    ensure(&old);
    thread::sleep(Duration::from_millis(600));
    assert!(watcher.try_wait().unwrap().is_none(), "its own peek leaves the watcher running: {}", log());

    ensure(&new);
    let left = exits_within(&mut watcher, Duration::from_secs(3));
    if !left {
        let _ = watcher.kill();
    }
    assert!(left, "the old watcher should leave: {}", log());
    // the new watcher starts its log afresh, without the old one's last line
    wait_for("the new watcher starts", &|log| log.contains("started") && !log.contains("takes over"));

    drop(server);
    fs::remove_file(&socket).unwrap();
    wait_for("the new watcher leaves with the server", &|log| log.contains("herdr server gone"));
}

#[test]
fn a_watcher_whose_binary_is_removed_leaves() {
    // An update of the plugin removes the old version's `.release/<version>/` (bin/peek): its watcher, running from
    // there, must leave so that the next peek run starts the new one
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    fs::create_dir_all(&state).unwrap();
    // Off: the watcher must not read the clipboard of whoever runs the tests.
    fs::write(state.join("select"), "off").unwrap();
    let socket = tmp.path().join("s.sock");
    let _server = UnixListener::bind(&socket).unwrap();
    let old = tmp.path().join("release-1.2.2").join("peek");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::copy(common::PEEK, &old).unwrap();

    let mut watcher = std::process::Command::new(&old)
        .arg("watch")
        .env("PEEK_STATE_DIR", &state)
        .env("HERDR_SOCKET_PATH", &socket)
        .env("PEEK_WATCH_CHECK_MS", "200")
        .env("PEEK_ACCESS", "local")
        .spawn()
        .unwrap();
    let started = Instant::now();
    while !fs::read_to_string(state.join("watch.log")).unwrap_or_default().contains("started") {
        assert!(started.elapsed() < Duration::from_secs(5), "the watcher did not start");
        thread::sleep(Duration::from_millis(50));
    }
    fs::remove_dir_all(old.parent().unwrap()).unwrap();
    let left = exits_within(&mut watcher, Duration::from_secs(5));
    if !left {
        let _ = watcher.kill();
    }
    assert!(left, "the watcher should leave once its binary is gone");
    let log = fs::read_to_string(state.join("watch.log")).unwrap();
    assert!(log.contains("peek binary replaced; exiting"), "{log}");
}

