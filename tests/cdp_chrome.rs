//! A real Chrome over the pipe (`cdp::launch`): skipped, with a line saying so, when none is found
//! (`cdp::launch::find_for_tests`: `$PEEK_CHROME`, the usual names on `PATH`, the macOS apps).
mod common;

use common::within;
use peek::base::platform::MainLoop;
use peek::cdp::launch::{find_for_tests, launch};
use peek::portable::main_loop::ChannelLoop;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

#[test]
fn launches_and_answers_browser_get_version() {
    let Some(chrome) = find_for_tests() else {
        eprintln!("cdp_chrome: skipped, no Chrome found");
        return;
    };
    // longer than `launch`'s own 30 s for an answer, so a browser that hangs is killed there and fails here
    let (product, sandboxed) = within(Duration::from_secs(45), move || {
        let profile = tempfile::tempdir().unwrap();
        let main = ChannelLoop::new();
        let mut started = launch(&chrome, profile.path(), main.poster()).expect("Chrome starts");
        let answer: Rc<RefCell<Option<Result<Value, String>>>> = Rc::default();
        let got = answer.clone();
        started.conn.call("Browser.getVersion", json!({}), Box::new(move |r| *got.borrow_mut() = Some(r)));
        main.run_until(|| answer.borrow().is_some());
        let version = answer.borrow_mut().take().unwrap().expect("a version");
        // Chrome dies (killed): the next call is answered with an error, not left waiting
        let _ = started.child.kill();
        let _ = started.child.wait();
        let got = answer.clone();
        started.conn.call("Browser.getVersion", json!({}), Box::new(move |r| *got.borrow_mut() = Some(r)));
        main.run_until(|| answer.borrow().is_some());
        let after = answer.borrow_mut().take().unwrap().expect_err("no answer from a dead Chrome");
        eprintln!("cdp_chrome: after the kill: {after}");
        (version["product"].as_str().unwrap_or_default().to_string(), started.sandboxed)
    });
    eprintln!("cdp_chrome: {product}, sandboxed: {sandboxed}");
    assert!(product.contains('/'), "{product}");
}

/// On Linux Chrome gets SIGKILL when the thread that started it ends (`PR_SET_PDEATHSIG`), whatever its pipe does:
/// the viewer quits by `process::exit`, so nothing else would stop it.
#[cfg(target_os = "linux")]
#[test]
fn chrome_dies_with_the_thread_that_started_it() {
    use std::os::unix::process::ExitStatusExt;
    let Some(chrome) = find_for_tests() else {
        eprintln!("cdp_chrome: skipped, no Chrome found");
        return;
    };
    let status = within(Duration::from_secs(45), move || {
        let profile = tempfile::tempdir().unwrap();
        let starter = std::thread::spawn(move || {
            let main = ChannelLoop::new();
            let started = launch(&chrome, profile.path(), main.poster()).expect("Chrome starts");
            // the pipe stays open (its ends are leaked), so only the thread's end can be what stops Chrome
            std::mem::forget(started.conn);
            std::mem::forget(profile);
            started.child
        });
        let mut child = starter.join().unwrap();
        child.wait().unwrap()
    });
    assert_eq!(status.signal(), Some(libc::SIGKILL), "{status:?}");
}
