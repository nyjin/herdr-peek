//! Starting Chrome (`cdp::launch`) against fake browsers, `sh` scripts that answer the first call or do not: the
//! retry without the sandbox, the pipe on fds 3 and 4, a start that never answers, and on Linux the main-thread
//! rule and `PR_SET_PDEATHSIG`. No real Chrome is needed. On Linux `launch` refuses any thread but the main one, so
//! this file runs without the test harness (`harness = false` in `Cargo.toml`), its cases on the main thread.
mod common;

use peek::base::platform::{ImageTransport, MainLoop, Payload, WebView};
use peek::cdp::launch::{launch, launch_within};
use peek::cdp::webview::CdpWebView;
use peek::portable::main_loop::ChannelLoop;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The variable that makes this binary the child of `chrome_dies_with_peek`, naming the fake browser it starts.
const CHILD: &str = "PEEK_TEST_LAUNCH_CHILD";

fn main() {
    if let Some(chrome) = std::env::var_os(CHILD) {
        child(Path::new(&chrome));
    }
    let mut cases: Vec<(&str, fn())> = vec![
        ("answers_with_its_sandbox", answers_with_its_sandbox),
        ("a_start_that_exits_is_retried_without_the_sandbox", a_start_that_exits_is_retried_without_the_sandbox),
        ("two_starts_that_exit_are_an_error", two_starts_that_exit_are_an_error),
        ("a_start_that_never_answers_times_out", a_start_that_never_answers_times_out),
        ("a_view_on_a_browser_that_went_fails_its_loads", a_view_on_a_browser_that_went_fails_its_loads),
    ];
    if cfg!(target_os = "linux") {
        cases.push(("launch_refuses_another_thread", launch_refuses_another_thread));
        cases.push(("chrome_dies_with_peek", chrome_dies_with_peek));
    }
    common::main_thread_tests(&cases, Duration::from_secs(20));
}

/// The fake browser's answer: read the first call from fd 3, answer it on fd 4, then stay (as the same process).
const ANSWER: &str = "head -c 1 <&3 >/dev/null || exit 2\nprintf '{\"id\":0,\"result\":{}}\\000' >&4\nexec sleep 60\n";

/// A fake browser in a temporary folder: `sh` running `body`.
fn fake(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Whether process `pid` still runs (a zombie does not count).
fn alive(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        // no /proc (macOS): ask the kernel
        return unsafe { libc::kill(pid as i32, 0) } == 0;
    };
    // `pid (comm) S ...`: the state follows the last `)`
    !stat.rsplit_once(')').is_some_and(|(_, rest)| rest.trim_start().starts_with('Z'))
}

fn answers_with_its_sandbox() {
    let dir = tempfile::tempdir().unwrap();
    let chrome = fake(dir.path(), "chrome", ANSWER);
    let main = ChannelLoop::new();
    let mut started = launch(&chrome, dir.path(), main.poster()).expect("the fake answers");
    assert!(started.sandboxed);
    let _ = started.child.kill();
    let _ = started.child.wait();
}

fn a_start_that_exits_is_retried_without_the_sandbox() {
    // exits at once unless started with `--no-sandbox`; then it reads fd 3 and answers on fd 4
    let dir = tempfile::tempdir().unwrap();
    let only_unsandboxed = format!("case \" $* \" in *\" --no-sandbox \"*) ;; *) exit 1 ;; esac\n{ANSWER}");
    let chrome = fake(dir.path(), "chrome", &only_unsandboxed);
    let main = ChannelLoop::new();
    let mut started = launch(&chrome, dir.path(), main.poster()).expect("the retry answers");
    assert!(!started.sandboxed);
    let _ = started.child.kill();
    let _ = started.child.wait();
}

fn two_starts_that_exit_are_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let chrome = fake(dir.path(), "chrome", "exit 1\n");
    let main = ChannelLoop::new();
    let Err(e) = launch(&chrome, dir.path(), main.poster()) else { panic!("a browser that never starts started") };
    assert!(e.to_string().contains("did not start"), "{e}");
}

fn a_start_that_never_answers_times_out() {
    // it neither answers nor exits: given up after the bound, and killed (not retried: it did not exit)
    let dir = tempfile::tempdir().unwrap();
    let pids = dir.path().join("pids");
    let chrome = fake(dir.path(), "chrome", &format!("echo $$ >> '{}'\nexec sleep 60\n", pids.display()));
    let main = ChannelLoop::new();
    // the bound leaves the fake ample time to write its pid, even on a loaded machine
    let Err(e) = launch_within(&chrome, dir.path(), main.poster(), Duration::from_secs(2)) else {
        panic!("a silent browser answered")
    };
    assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
    let started: Vec<u32> = std::fs::read_to_string(&pids).unwrap().lines().map(|l| l.parse().unwrap()).collect();
    assert_eq!(started.len(), 1, "started {started:?}");
    // killed and reaped: no `sleep 60` is left behind
    assert!(!alive(started[0]), "the fake browser {} is left running", started[0]);
}

/// Tiles go nowhere: no snapshot is taken here.
struct NoImages;
impl ImageTransport for NoImages {
    fn stash(&self, _: u32, _: u32, _: &mut dyn FnMut(&mut [u8])) -> Result<Payload, String> {
        Err("no tiles here".into())
    }
    fn discard(&self, _: &Payload) {}
}

fn a_view_on_a_browser_that_went_fails_its_loads() {
    // a browser that answers the first call, then exits: the view's page is never made, and its session fails; a
    // load then says so at once, instead of a navigation that never happens
    let dir = tempfile::tempdir().unwrap();
    let chrome = fake(dir.path(), "chrome", "head -c 1 <&3 >/dev/null\nprintf '{\"id\":0,\"result\":{}}\\000' >&4\n");
    let main = ChannelLoop::new();
    let launched = launch(&chrome, dir.path(), main.poster()).expect("the fake answers");
    common::kill_on_timeout(launched.child.id());
    let web = CdpWebView::new(launched, std::rc::Rc::new(NoImages), Box::new(|_| {}));
    let failed = std::cell::RefCell::new(None);
    let start = std::time::Instant::now();
    main.run_until(|| {
        assert!(start.elapsed() < Duration::from_secs(5), "the session never failed");
        *failed.borrow_mut() = web.load("file:///nowhere.html").err();
        failed.borrow().is_some()
    });
    let e = failed.take().unwrap();
    assert!(e.contains("making the page"), "{e}");
}

fn launch_refuses_another_thread() {
    // `PR_SET_PDEATHSIG` fires when the thread that started the child ends: only the main thread may start one
    let dir = tempfile::tempdir().unwrap();
    let chrome = fake(dir.path(), "chrome", ANSWER);
    let path = chrome.clone();
    let result = std::thread::spawn(move || {
        let main = ChannelLoop::new();
        launch(&path, &std::env::temp_dir(), main.poster()).map(|mut s| {
            let _ = s.child.kill();
            let _ = s.child.wait();
        })
    });
    let Err(e) = result.join().unwrap() else { panic!("launched from another thread") };
    assert!(e.to_string().contains("main thread"), "{e}");
}

fn chrome_dies_with_peek() {
    // this binary again as the child: it starts the fake, says its pid, and quits by `process::exit`, as the viewer
    // does, leaving its connection and pipe in place; the fake must be gone soon after
    let dir = tempfile::tempdir().unwrap();
    let chrome = fake(dir.path(), "chrome", ANSWER);
    let out = std::process::Command::new(std::env::current_exe().unwrap()).env(CHILD, &chrome).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let pid: u32 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
    let start = std::time::Instant::now();
    while alive(pid) {
        assert!(start.elapsed() < Duration::from_secs(5), "the fake browser {pid} outlived peek");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `chrome_dies_with_peek`'s child: start `chrome`, print its pid, and exit without dropping anything.
fn child(chrome: &Path) -> ! {
    let main = ChannelLoop::new();
    let started = launch(chrome, &std::env::temp_dir(), main.poster()).expect("the fake answers");
    println!("{}", started.child.id());
    std::process::exit(0);
}
