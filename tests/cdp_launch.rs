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

/// `compose::launch_first` as a viewer starts (remembered skips honoured, failures recorded), its log in `log`.
fn first(
    candidates: &[(PathBuf, peek::cdp::chrome::Source)],
    cache: &Path,
    profile: &Path,
    main: &ChannelLoop,
    within: Duration,
    log: &mut Vec<String>,
) -> Option<(peek::cdp::launch::Launched, PathBuf)> {
    let skips = peek::compose::Skips::Remember;
    peek::compose::launch_first(candidates, cache, profile, main.poster(), within, skips, &mut |l| log.push(l))
}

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
        ("a_browser_that_does_not_answer_is_skipped", a_browser_that_does_not_answer_is_skipped),
        ("a_silent_browser_is_remembered", a_silent_browser_is_remembered),
        ("when_no_browser_answers_the_shell_is_downloaded", when_no_browser_answers_the_shell_is_downloaded),
        ("a_broken_newest_cached_shell_falls_back", a_broken_newest_cached_shell_falls_back),
    ];
    if cfg!(target_os = "linux") {
        cases.push(("launch_refuses_another_thread", launch_refuses_another_thread));
        cases.push(("chrome_dies_with_peek", chrome_dies_with_peek));
    }
    common::main_thread_tests(&cases, Duration::from_secs(20));
}

/// The fake browser's answer: read the first call from fd 3, answer it on fd 4, then stay (as the same process).
const ANSWER: &str = "head -c 1 <&3 >/dev/null || exit 2\nprintf '{\"id\":0,\"result\":{}}\\000' >&4\nexec sleep 60\n";

/// A fake browser at `dir/name`, the folder made: `sh` running `body`.
fn fake_in(dir: &Path, name: &str, body: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    fake(dir, name, body)
}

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

fn a_browser_that_does_not_answer_is_skipped() {
    // a found browser that hangs (Brave 158 on a Mac did) must not stop the viewer: the next one is started, and
    // the skip is logged with its reason
    use peek::cdp::chrome::Source;
    let dir = tempfile::tempdir().unwrap();
    let silent = fake(dir.path(), "silent", "exec sleep 60\n");
    let broken = dir.path().join("missing");
    let working = fake(dir.path(), "working", ANSWER);
    let main = ChannelLoop::new();
    let mut log = Vec::new();
    let candidates = [(silent.clone(), Source::Path), (broken.clone(), Source::Path), (working.clone(), Source::Path)];
    // the working fake must answer within it on a loaded machine (the full suite): 1 s was once too short
    let within = Duration::from_secs(3);
    let (cache, profile) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (cache, profile) = (cache.path(), profile.path());
    let (mut started, chosen) = first(&candidates, cache, profile, &main, within, &mut log).expect("the working one");
    common::kill_on_timeout(started.child.id());
    assert_eq!(chosen, working);
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(log[0].contains(&silent.display().to_string()) && log[0].contains("did not answer"), "{log:?}");
    assert!(log[1].contains(&broken.display().to_string()), "{log:?}");
    let _ = started.child.kill();
    let _ = started.child.wait();
    // none starts: none is chosen, each logged
    let mut log = Vec::new();
    let silent_only = [(silent, Source::Path)];
    let none = first(&silent_only, cache, profile, &main, within, &mut log);
    assert!(none.is_none());
    assert_eq!(log.len(), 1);
}

fn a_silent_browser_is_remembered() {
    // a browser that did not answer is skipped at once on later starts, until it changes (an update); one named by
    // PEEK_CHROME is always tried
    use peek::cdp::chrome::{skipped, Source};
    let dir = tempfile::tempdir().unwrap();
    let silent = fake(dir.path(), "silent", "exec sleep 60\n");
    let working = fake(dir.path(), "working", ANSWER);
    let (cache, profile) = (dir.path().join("cache"), dir.path().join("profile"));
    std::fs::create_dir_all(&profile).unwrap();
    let main = ChannelLoop::new();
    let within = Duration::from_secs(3);
    let candidates = [(silent.clone(), Source::Path), (working.clone(), Source::Path)];
    let start = |log: &mut Vec<String>| {
        let t0 = std::time::Instant::now();
        let (mut started, chosen) = first(&candidates, &cache, &profile, &main, within, log).expect("the working one");
        let _ = started.child.kill();
        let _ = started.child.wait();
        assert_eq!(chosen, working);
        t0.elapsed()
    };
    let mut log = Vec::new();
    assert!(start(&mut log) >= within, "the first start waits for the silent one");
    assert_eq!(skipped(&cache).iter().map(|s| s.path.clone()).collect::<Vec<_>>(), [silent.clone()]);
    // remembered: no wait
    let mut log = Vec::new();
    assert!(start(&mut log) < within, "skipped at once: {log:?}");
    assert!(log.iter().any(|l| l.contains("remembered")), "{log:?}");
    // the browser changed: tried again
    let later = std::time::SystemTime::now() + Duration::from_secs(60);
    std::fs::File::options().write(true).open(&silent).unwrap().set_modified(later).unwrap();
    let mut log = Vec::new();
    assert!(start(&mut log) >= within, "tried again after its change: {log:?}");
    // PEEK_CHROME's is never remembered
    let named = fake(dir.path(), "named", "exec sleep 60\n");
    let mut log = Vec::new();
    let candidates = [(named.clone(), Source::PeekChrome), (working.clone(), Source::Path)];
    let (mut started, _) = first(&candidates, &cache, &profile, &main, within, &mut log).expect("the working one");
    let _ = started.child.kill();
    let _ = started.child.wait();
    assert!(!skipped(&cache).iter().any(|s| s.path == named));
}

fn when_no_browser_answers_the_shell_is_downloaded() {
    // the only browser found hangs: peek's own chrome-headless-shell is downloaded (the last resort) and started,
    // and held in the cache while it runs
    use peek::cdp::chrome::Source;
    let dir = tempfile::tempdir().unwrap();
    let silent = fake(dir.path(), "silent", "exec sleep 60\n");
    let shell = format!("case \"$1\" in --version) echo 'Google Chrome for Testing 5.0.0.1'; exit 0 ;; esac\n{ANSWER}");
    let (feed, _) = common::server("5.0.0.1", common::shell_zip(&shell), false);
    let cache = dir.path().join("cache");
    let profile = dir.path().join("profile");
    let main = ChannelLoop::new();
    let mut log = Vec::new();
    let candidates = [(silent.clone(), Source::Path)];
    // the downloaded fake shell must answer within it on a loaded machine (the full suite), as in
    // `a_browser_that_does_not_answer_is_skipped`; only the silent candidate spends it all
    let within = Duration::from_secs(3);
    std::fs::create_dir_all(&profile).unwrap();
    let mut record = |l| log.push(l);
    let poster = main.poster();
    let first = peek::compose::start_chrome_from(&candidates, &cache, &feed, &profile, poster, within, &mut record);
    let mut started = first.expect("the downloaded shell starts");
    common::kill_on_timeout(started.launched.child.id());
    assert_eq!(started.source, Source::Cache);
    assert!(started.chrome.starts_with(cache.join("5.0.0.1")), "{}", started.chrome.display());
    assert!(started.hold.is_some(), "the version is held while it runs");
    assert!(log.iter().any(|l| l.contains("skipped") && l.contains(&silent.display().to_string())), "{log:?}");
    let _ = started.launched.child.kill();
    let _ = started.launched.child.wait();
    // a cached shell that was tried and failed is not downloaded again: the error says it did not start
    let broken = [(silent, Source::Cache)];
    let Err(e) = peek::compose::start_chrome_from(&broken, &cache, &feed, &profile, main.poster(), within, &mut |_| {})
    else {
        panic!("a failing cached shell started")
    };
    assert!(e.to_string().contains("did not start"), "{e}");
}

fn a_broken_newest_cached_shell_falls_back() {
    // the newest cached version does not start (it exits): the older one that runs is used, and nothing downloads
    use peek::cdp::chrome::{candidates, LocateEnv, Source};
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let shell = |version: &str, body: &str| {
        let folder = cache.join(version).join(format!("chrome-headless-shell-{}", peek::cdp::chrome::platform()));
        fake_in(&folder, "chrome-headless-shell", body)
    };
    shell("2.0.0.2", "exit 1\n");
    let older = shell("2.0.0.1", ANSWER);
    let env = LocateEnv { peek_chrome: None, path: vec![], cache: cache.clone() };
    let found = candidates(&env);
    assert_eq!(found.iter().filter(|(_, s)| *s == Source::Cache).count(), 2, "{found:?}");
    let profile = dir.path().join("profile");
    std::fs::create_dir_all(&profile).unwrap();
    let main = ChannelLoop::new();
    let (unused_feed, within) = ("http://127.0.0.1:9/feed.json", Duration::from_secs(3));
    let mut log = Vec::new();
    let mut record = |l| log.push(l);
    let poster = main.poster();
    let got = peek::compose::start_chrome_from(&found, &cache, unused_feed, &profile, poster, within, &mut record);
    let mut started = got.expect("the older shell starts");
    common::kill_on_timeout(started.launched.child.id());
    assert_eq!(started.chrome, older);
    let _ = started.launched.child.kill();
    let _ = started.launched.child.wait();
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
