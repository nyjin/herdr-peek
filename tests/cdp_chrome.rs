//! A real Chrome over the pipe (`cdp::launch`): skipped, with a line saying so, when none is found
//! (`cdp::launch::find_for_tests`: `$PEEK_CHROME`, the usual names on `PATH`, the macOS apps). On Linux `launch`
//! refuses any thread but the main one, so this file runs without the test harness (`harness = false`).
mod common;

use peek::base::platform::MainLoop;
use peek::cdp::launch::{find_for_tests, launch};
use peek::portable::main_loop::ChannelLoop;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

fn main() {
    // longer than `launch`'s own 30 s for an answer, so a browser that hangs is killed there and fails here
    common::main_thread_tests(
        &[("launches_and_answers_browser_get_version", launches_and_answers_browser_get_version)],
        Duration::from_secs(45),
    );
}

fn launches_and_answers_browser_get_version() {
    let Some(chrome) = find_for_tests() else {
        eprintln!("cdp_chrome: skipped, no Chrome found");
        return;
    };
    let profile = tempfile::tempdir().unwrap();
    let main = ChannelLoop::new();
    let mut started = launch(&chrome, profile.path(), main.poster()).expect("Chrome starts");
    common::kill_on_timeout(started.child.id());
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
    let product = version["product"].as_str().unwrap_or_default();
    eprintln!("cdp_chrome: {product}, sandboxed: {}; after the kill: {after}", started.sandboxed);
    assert!(product.contains('/'), "{product}");
}
