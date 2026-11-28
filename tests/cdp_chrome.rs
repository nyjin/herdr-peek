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
        let _ = started.child.kill();
        let _ = started.child.wait();
        let version = answer.borrow_mut().take().unwrap().expect("a version");
        (version["product"].as_str().unwrap_or_default().to_string(), started.sandboxed)
    });
    eprintln!("cdp_chrome: {product}, sandboxed: {sandboxed}");
    assert!(product.contains('/'), "{product}");
}
