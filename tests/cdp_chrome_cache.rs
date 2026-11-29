//! Which Chrome (`cdp::chrome`): the locator's order, Chrome for Testing's feed, version order, and peek's own
//! `chrome-headless-shell` in the cache: downloaded with progress, once for two viewers, updated beside the old one and
//! pruned to two, never left half unpacked, and kept when the feed cannot be reached. The downloads come from a server
//! on 127.0.0.1 in the test, serving a small zip whose "Chrome" is a script that answers `--version`.
mod common;

use common::{answering_zip, cached, exe, feed, server, shell_zip, Reply};
use peek::cdp::chrome::{
    candidates, check_for_update, ensure, hold, latest_stable, locate, missing_libraries, newer, platform, LocateEnv,
    Progress, Source,
};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A file of `tests/fixtures`.
fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap()
}

/// The names in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .map(|d| d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    out.sort();
    out
}

fn version_of(exe: &Path) -> String {
    let out = std::process::Command::new(exe).arg("--version").output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn locate_prefers_peek_chrome_then_path_then_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b, cache) = (tmp.path().join("a"), tmp.path().join("b"), tmp.path().join("cache"));
    // `chromium` comes first on PATH, but `google-chrome` comes first among the names
    let chromium = exe(&a, "chromium", "");
    let chrome = exe(&b, "google-chrome", "");
    // a file of the name that is not executable is no browser
    std::fs::write(a.join("google-chrome-stable"), "").unwrap();
    let (old, new) = (cached(&cache, "157.0.7000.10"), cached(&cache, "158.0.8127.9"));
    let peek_chrome = tmp.path().join("my-chrome");
    let path = vec![a.clone(), b.clone()];
    let env = LocateEnv { peek_chrome: Some(peek_chrome.clone()), path, cache: cache.clone() };
    assert_eq!(locate(&env), Some(peek_chrome.clone()));
    // and the rest, in order, for a launch that skips one that does not start
    let all: Vec<(PathBuf, Source)> = candidates(&env);
    assert_eq!(all, [
        (peek_chrome, Source::PeekChrome),
        (chrome.clone(), Source::Path),
        (chromium, Source::Path),
        (new.clone(), Source::Cache),
        // every cached version, newest first: a newest one that does not run falls back to an older one
        (old.clone(), Source::Cache),
    ]);
    let env = LocateEnv { peek_chrome: None, ..env };
    assert_eq!(locate(&env), Some(chrome));
    let env = LocateEnv { path: vec![], ..env };
    assert_eq!(locate(&env), Some(new), "the newest cached version, not {}", old.display());
    let env = LocateEnv { cache: tmp.path().join("empty"), ..env };
    assert_eq!(locate(&env), None);
}

#[test]
fn latest_stable_reads_the_feed() {
    let json = fixture("cft-feed.json");
    let url = |p: &str| {
        let base = "https://storage.googleapis.com/chrome-for-testing-public/158.0.8127.88";
        format!("{base}/{p}/chrome-headless-shell-{p}.zip")
    };
    for p in ["linux64", "linux-arm64", "mac-arm64"] {
        assert_eq!(latest_stable(&json, p), Some(("158.0.8127.88".to_string(), url(p))), "{p}");
    }
    // Stable only (Beta is newer), and only a platform it has
    assert_eq!(latest_stable(&json, "linux-riscv64"), None);
    assert_eq!(latest_stable("not json", "linux64"), None);
    assert!(["linux64", "linux-arm64", "mac-arm64", "mac-x64"].contains(&platform()), "{}", platform());
}

#[test]
fn newer_compares_numerically() {
    assert!(newer("158.0.10.1", "158.0.9.99"));
    assert!(!newer("158.0.9.99", "158.0.10.1"));
    assert!(newer("159.0.0.0", "158.9.9999.9"));
    assert!(!newer("158.0.8127.88", "158.0.8127.88"));
    assert!(newer("158.0.8127.88.1", "158.0.8127.88"));
}

#[test]
fn ensure_downloads_unpacks_and_reports_progress() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("chrome");
    let zip = answering_zip("1.2.3.4");
    let (feed_url, _) = server("1.2.3.4", zip.clone(), false);
    let mut events = Vec::new();
    let path = ensure(&cache, &feed_url, &mut |p| events.push(p)).expect("a download");
    assert!(path.starts_with(cache.join("1.2.3.4")), "{}", path.display());
    assert_eq!(path.file_name().unwrap(), "chrome-headless-shell");
    assert!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o111 != 0, "executable");
    assert_eq!(version_of(&path), "Google Chrome for Testing 1.2.3.4");
    // in order: what is fetched, the bytes as they come, the unpacking, where it went
    let bytes = Some(zip.len() as u64);
    let found = Progress::Found { version: "1.2.3.4".into(), platform: platform().into(), bytes };
    assert_eq!(events.first(), Some(&found), "{events:?}");
    let downloaded: Vec<u64> =
        events.iter().filter_map(|e| if let Progress::Downloaded(n) = e { Some(*n) } else { None }).collect();
    assert!(!downloaded.is_empty() && downloaded.windows(2).all(|w| w[0] <= w[1]), "{events:?}");
    assert_eq!(downloaded.last(), Some(&(zip.len() as u64)));
    assert_eq!(&events[events.len() - 2..], [Progress::Unpacking, Progress::Done(path.clone())]);
    // a second ensure finds it: no event, the same path
    let mut again = Vec::new();
    assert_eq!(ensure(&cache, &feed_url, &mut |p| again.push(p)).unwrap(), path);
    assert!(again.is_empty(), "{again:?}");
}

#[test]
fn two_ensures_download_once() {
    // Review Focus 1: two viewers on a machine without Chrome; one downloads, the other waits on the lock and uses
    // the same copy
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("chrome");
    let (feed_url, asked) = server("2.0.0.1", answering_zip("2.0.0.1"), true);
    let both: Vec<PathBuf> = (0..2)
        .map(|_| {
            let (cache, feed_url) = (cache.clone(), feed_url.clone());
            std::thread::spawn(move || ensure(&cache, &feed_url, &mut |_| {}).unwrap())
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|t| t.join().unwrap())
        .collect();
    assert_eq!(both[0], both[1]);
    let downloads = asked.lock().unwrap().iter().filter(|p| p.ends_with("shell.zip")).count();
    assert_eq!(downloads, 1, "{:?}", asked.lock().unwrap());
    assert_eq!(names(&cache), [".lock", "2.0.0.1"]);
}

#[test]
fn a_viewer_waiting_on_another_download_says_so() {
    // the cache's lock is held (another viewer downloading): `ensure` says it waits, then goes on once it is free
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("chrome");
    std::fs::create_dir_all(&cache).unwrap();
    let other = std::fs::File::create(cache.join(".lock")).unwrap();
    other.lock().unwrap();
    let (feed_url, _) = server("2.0.0.2", answering_zip("2.0.0.2"), false);
    let (tx, rx) = std::sync::mpsc::channel();
    let c = cache.clone();
    let waiter = std::thread::spawn(move || ensure(&c, &feed_url, &mut |p| tx.send(p).unwrap()).unwrap());
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Progress::Waiting);
    drop(other);
    waiter.join().unwrap();
    assert!(matches!(rx.recv().unwrap(), Progress::Found { .. }));
}

#[test]
fn the_download_must_be_https() {
    // a feed naming a plain-HTTP download elsewhere than this machine is refused before any connection
    let feed = serde_json::json!({"channels": {"Stable": {"version": "6.0.0.1", "downloads": {
        "chrome-headless-shell": [{"platform": platform(), "url": "http://downloads.example/shell.zip"}]
    }}}});
    let body = feed.to_string().into_bytes();
    let (bound, asked) = common::serve(move |_| Reply::Body(body.clone()));
    let tmp = tempfile::tempdir().unwrap();
    let feed_url = format!("http://127.0.0.1:{bound}/feed.json");
    let e = ensure(&tmp.path().join("chrome"), &feed_url, &mut |_| {}).unwrap_err();
    assert!(e.to_string().contains("https"), "{e}");
    assert_eq!(asked.lock().unwrap().len(), 1, "only the feed");
}

#[test]
fn peek_chrome_probes_what_it_names() {
    // `peek chrome`: the first browser on PATH hangs and is skipped with its reason; the next answers and is named.
    // Its probe is shorter than a viewer's wait, so it never records a skip, and it tries a remembered browser
    // again, clearing the record when the browser answers now
    use peek::cdp::chrome::{remember_skip, remembered_skip, skipped};
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    // the fakes name their tools by full path, so `PATH` can hold their folder alone: a machine with a real browser
    // in `/usr/bin` (GitHub's runner has `google-chrome` there) would otherwise answer before them
    let answer = "/usr/bin/head -c 1 <&3 >/dev/null\nprintf '{\"id\":0,\"result\":{}}\\000' >&4\nexec /bin/sleep 60\n";
    let silent = exe(&bin, "google-chrome", "exec /bin/sleep 60\n");
    let working = exe(&bin, "chromium", answer);
    let cache = tmp.path().join("peek/chrome");
    let run = || {
        let mut cmd = common::peek_command();
        cmd.arg("chrome").env("PATH", &bin).env("XDG_CACHE_HOME", tmp.path());
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
    };
    let first = run();
    assert!(first.contains(&format!("skipped {}", silent.display())) && first.contains("did not answer"), "{first}");
    assert!(first.contains(&format!("{} (from PATH)", working.display())), "{first}");
    assert!(skipped(&cache).is_empty(), "a probe records nothing: {:?}", skipped(&cache));
    // a viewer remembered both; the probe tries them again, and clears the one that answers now
    remember_skip(&cache, &silent, "did not answer within 30s");
    remember_skip(&cache, &working, "did not answer within 30s (a loaded machine)");
    let second = run();
    // tried, not skipped as remembered
    assert!(!second.contains(": remembered:"), "{second}");
    assert!(second.contains(&format!("{} answers now", working.display())), "{second}");
    assert!(remembered_skip(&cache, &working).is_none(), "cleared");
    assert!(remembered_skip(&cache, &silent).is_some(), "kept: it still does not answer");
}

#[test]
fn a_remembered_skip_expires() {
    // a browser slow once (a cold start on a loaded machine) is not skipped for ever: a record ends after a week
    use peek::cdp::chrome::{remember_skip, remembered_skip, skipped};
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("chrome");
    let browser = exe(&tmp.path().join("bin"), "chromium", "");
    remember_skip(&cache, &browser, "did not answer within 30s");
    assert!(remembered_skip(&cache, &browser).is_some());
    // the record made eight days ago
    let file = cache.join("skip.json");
    let mut records: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let eight_days = 8 * 24 * 3600;
    let at = records[0]["at"].as_u64().expect("a record says when it was made");
    records[0]["at"] = serde_json::json!(at - eight_days);
    std::fs::write(&file, records.to_string()).unwrap();
    assert!(remembered_skip(&cache, &browser).is_none(), "expired");
    assert!(skipped(&cache).is_empty(), "and dropped");
}

#[test]
fn offline_check_keeps_the_cached_chrome() {
    // Review Focus 3: the feed cannot be reached; the check fails (it is only logged) and the cache still serves
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("chrome");
    let exe = cached(&cache, "1.0.0.1");
    // port 9 (discard): nothing listens there
    let feed_url = "http://127.0.0.1:9/feed.json".to_string();
    assert!(check_for_update(&cache, &feed_url).is_err());
    let env = LocateEnv { peek_chrome: None, path: vec![], cache: cache.clone() };
    assert_eq!(locate(&env), Some(exe));
    // nothing was downloaded or removed
    assert_eq!(names(&cache), ["1.0.0.1"]);
}

#[test]
fn update_installs_next_to_the_old_and_prunes_to_two() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("chrome");
    let (oldest, _) = (cached(&cache, "1.0.0.1"), cached(&cache, "1.0.0.2"));
    let (feed_url, asked) = server("1.0.0.3", answering_zip("1.0.0.3"), false);
    assert_eq!(check_for_update(&cache, &feed_url).unwrap(), Some("1.0.0.3".to_string()));
    // the new one runs, the two newest stay
    assert_eq!(names(&cache), [".lock", "1.0.0.2", "1.0.0.3"]);
    let env = LocateEnv { peek_chrome: None, path: vec![], cache: cache.clone() };
    assert_eq!(version_of(&locate(&env).unwrap()), "Google Chrome for Testing 1.0.0.3");
    assert!(!oldest.exists());
    // nothing newer: no download
    assert_eq!(check_for_update(&cache, &feed_url).unwrap(), None);
    assert_eq!(asked.lock().unwrap().iter().filter(|p| p.ends_with("shell.zip")).count(), 1);

    // a version a running viewer holds is kept, however old
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("chrome");
    let held = cached(&cache, "1.0.0.1");
    cached(&cache, "1.0.0.2");
    let _in_use = hold(&cache, &held).expect("held");
    // a browser outside the cache is held by nothing
    assert!(hold(&cache, Path::new("/usr/bin/chromium")).is_none());
    assert_eq!(check_for_update(&cache, &feed_url).unwrap(), Some("1.0.0.3".to_string()));
    let kept: Vec<String> = names(&cache).into_iter().filter(|n| !n.starts_with('.')).collect();
    assert_eq!(kept, ["1.0.0.1", "1.0.0.2", "1.0.0.3"]);
}

#[test]
fn failed_download_leaves_no_partial_version() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("chrome");
    // cut short: half the zip, though the length claims all of it
    let zip = answering_zip("3.0.0.1");
    let half = zip[..zip.len() / 2].to_vec();
    let port = std::sync::Arc::new(std::sync::OnceLock::<u16>::new());
    let p = port.clone();
    let full = zip.len();
    let (bound, _) = common::serve(move |path| match path {
        "/feed.json" => Reply::Body(feed(*p.get().unwrap(), "3.0.0.1")),
        "/3.0.0.1/shell.zip" => Reply::Cut(half.clone(), full),
        _ => Reply::NotFound,
    });
    port.set(bound).unwrap();
    let feed_url = format!("http://127.0.0.1:{bound}/feed.json");
    assert!(ensure(&cache, &feed_url, &mut |_| {}).is_err());
    assert_eq!(names(&cache), [".lock"], "no version, no temporary folder");
    // a download whose Chrome does not run (`--version` fails) is not installed either
    let (feed_url, _) = server("3.0.0.2", shell_zip("exit 3\n"), false);
    let e = ensure(&cache, &feed_url, &mut |_| {}).unwrap_err();
    assert!(e.to_string().contains("--version"), "{e}");
    assert_eq!(names(&cache), [".lock"]);
    // nor one the server does not have
    let (bound, _) = common::serve(|_| Reply::NotFound);
    assert!(ensure(&cache, &format!("http://127.0.0.1:{bound}/feed.json"), &mut |_| {}).is_err());
    assert_eq!(names(&cache), [".lock"]);
}

#[test]
fn a_feed_version_that_is_no_version_is_refused() {
    // the version names a folder in the cache: never a path
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("chrome");
    let (feed_url, asked) = server("../escape", answering_zip("x"), false);
    let e = ensure(&cache, &feed_url, &mut |_| {}).unwrap_err();
    assert!(e.to_string().contains("no version"), "{e}");
    assert!(!tmp.path().join("escape").exists());
    assert!(!asked.lock().unwrap().iter().any(|p| p.ends_with("shell.zip")), "nothing downloaded");
}

#[test]
fn an_interrupted_download_is_cleared_by_the_next() {
    // a viewer closed during a download leaves its temporary folder; the next download, under the lock, removes it
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("chrome");
    std::fs::create_dir_all(cache.join(".download-1.0.0.9-99999/unpacked")).unwrap();
    let (feed_url, _) = server("4.0.0.1", answering_zip("4.0.0.1"), false);
    ensure(&cache, &feed_url, &mut |_| {}).unwrap();
    assert_eq!(names(&cache), [".lock", "4.0.0.1"]);
}

#[test]
fn missing_libraries_are_named() {
    let ldd = fixture("ldd-missing.txt");
    assert_eq!(missing_libraries(&ldd), ["libnss3.so", "libgbm.so.1"]);
    assert!(missing_libraries("\tlibc.so.6 => /lib/libc.so.6 (0x1)\n").is_empty());
}
