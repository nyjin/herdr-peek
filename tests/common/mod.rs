//! Fixtures shared by the test files: temporary folders and git repositories, files written into them, a path
//! resolution context, colours, and the `peek` binary with a clean environment. Each test file uses what it needs.
#![allow(dead_code)]
use peek::base::color::Rgb;
use peek::core::{Effect, Timer};
use peek::services::resolve::Context;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The `peek` binary cargo built for the tests.
pub const PEEK: &str = env!("CARGO_BIN_EXE_peek");

/// A temporary folder, removed when dropped, at its real path: on macOS the temp folder sits behind the
/// /var -> /private/var link.
pub struct Temp {
    _dir: tempfile::TempDir,
    pub root: PathBuf,
}

impl Temp {
    pub fn new() -> Temp {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        Temp { _dir: dir, root }
    }

    /// A temporary folder that is a git repository.
    pub fn repo() -> Temp {
        let t = Temp::new();
        git_init(&t.root);
        t
    }
}

/// A folder that holds no file and that no test writes to, the same for the whole test binary: a name tempfile made
/// unique, removed at once. For paths that must not exist (documents a core test names but never reads).
pub fn nowhere() -> &'static Path {
    static GONE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    GONE.get_or_init(|| tempfile::tempdir().unwrap().path().to_path_buf())
}

/// `git init` in `dir`, created first.
pub fn git_init(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    let ok = Command::new("git").args(["init", "-q"]).arg(dir).status().unwrap().success();
    assert!(ok, "git init failed in {}", dir.display());
}

/// Writes `bytes` to `rel` under `dir`, creating the folders on the way, and returns its path (`dir` joined with
/// `rel`).
pub fn write_file(dir: &Path, rel: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    path
}

/// The context of a pane working in `cwd`, with the home folder, Claude's temp folders and its projects under
/// `root` (`home`, `claude-tmp`, `projects`).
pub fn ctx(cwd: &Path, root: &Path, session: Option<&str>) -> Context {
    Context {
        cwd: cwd.to_path_buf(),
        session_id: session.map(String::from),
        home: root.join("home"),
        tmp_root: root.join("claude-tmp"),
        projects_root: root.join("projects"),
    }
}

/// `0xrrggbb` as a colour.
pub fn rgb(hex: u32) -> Rgb {
    Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The variables of the herdr session running the tests that never reach a `peek` child. With `HERDR_SOCKET_PATH`
/// a peek run would start a clipboard watcher for that herdr, and with `HERDR_CONFIG_PATH` write its key binding into
/// that herdr's config.
const HERDR_VARS: [&str; 7] = [
    "HERDR_PANE_ID",
    "HERDR_BIN_PATH",
    "HERDR_SOCKET_PATH",
    "HERDR_PLUGIN_CLICKED_URL",
    "HERDR_CONFIG_PATH",
    "PEEK_HERDR",
    "PEEK_OPEN",
];

/// The `peek` binary without `HERDR_VARS` or `PEEK_CHROME`. Each child gets its own environment: the test process's
/// is shared by every test thread. `PEEK_CHROME` picks the Chrome the cdp tests start (`find_for_tests`); a `peek`
/// child finds its Chrome where its test put one.
pub fn peek_command() -> Command {
    let mut cmd = Command::new(PEEK);
    for key in HERDR_VARS {
        cmd.env_remove(key);
    }
    cmd.env_remove("PEEK_CHROME");
    cmd
}

/// What a draw stands for in `fold_draws`: the draw for the key or event at `t`, its tiles placed.
pub fn drew(t: f64) -> Effect {
    Effect::Log(serde_json::json!({ "drew": t }), None)
}

/// `fx` (a core method's effects) with each draw that placed its tiles folded into `drew(t)`: the screen written
/// (tile placements among it), the draw's log line, timed from the key or event at `t`, then the prefetch 40 ms later
/// or, when another draw was asked for meanwhile, that draw at once.
pub fn fold_draws(fx: Vec<Effect>) -> Vec<Effect> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < fx.len() {
        match draw_at(&fx[i..]) {
            Some(t) => {
                out.push(drew(t));
                i += 3;
            }
            None => {
                out.push(fx[i].clone());
                i += 1;
            }
        }
    }
    out
}

/// The key or event time of the draw at the head of `fx`, if a draw that placed its tiles is there.
fn draw_at(fx: &[Effect]) -> Option<f64> {
    let [Effect::Write(s), Effect::Log(line, Some((key, t))), Effect::After(ms, timer), ..] = fx else {
        return None;
    };
    let then = matches!((ms, timer), (40, Timer::Prefetch) | (0, Timer::Draw(_)));
    (*key == "key_to_written" && line["ev"] == "draw" && s.contains("\x1b_Ga=p") && then).then_some(*t)
}

/// Runs `body` on a thread of its own and returns what it returns; fails when it has not returned within 5 s. For
/// tests that run a main loop (`ChannelLoop`, made inside `body`: a loop stays on one thread), so a loop that never
/// gets where the test waits fails the test instead of hanging it.
pub fn within_5s<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> T {
    within(std::time::Duration::from_secs(5), body)
}

/// `within_5s` with another bound (a real Chrome's cold start can take seconds).
pub fn within<T: Send + 'static>(bound: std::time::Duration, body: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(body());
    });
    match rx.recv_timeout(bound) {
        Ok(value) => value,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("the test body did not finish within {bound:?}"),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => panic!("the test body panicked (its message is above)"),
    }
}

/// Process groups the watchdog of `main_thread_tests` stops before it ends a run: a case's Chrome and its helpers,
/// which on macOS nothing else would stop (no `PR_SET_PDEATHSIG` there).
static CHILDREN: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// Have the watchdog stop the process group led by `pid` (asked to end, then killed) if it ends the run.
pub fn kill_on_timeout(pid: u32) {
    CHILDREN.lock().unwrap().push(pid);
}

/// The cases of a test file that runs without the harness (`harness = false`), on the main thread, in order: on
/// Linux Chrome may only be started from there (`cdp::launch`). A case that panics fails the run; one that has not
/// finished within `bound` ends it with a failure. An argument that is no flag runs only the cases whose names hold
/// it. Prints a summary in the harness's form, which `scripts/test-linux.sh` counts.
pub fn main_thread_tests(cases: &[(&str, fn())], bound: std::time::Duration) {
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--list") {
        for (name, _) in cases {
            println!("{name}: test");
        }
        return;
    }
    let filter = args.iter().find(|a| !a.starts_with('-')).cloned();
    let running: Arc<Mutex<Option<(String, Instant)>>> = Arc::default();
    let watched = running.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if let Some((name, since)) = watched.lock().unwrap().as_ref() {
            if since.elapsed() > bound {
                eprintln!("test {name} ... FAILED: did not finish within {bound:?}");
                // SIGTERM first, which a Chrome answers by closing its helpers too, then SIGKILL
                let pids = CHILDREN.lock().unwrap().clone();
                for signal in [libc::SIGTERM, libc::SIGKILL] {
                    // a Chrome leads a process group of its own (`cdp::launch`): its helpers go with it
                    for &pid in &pids {
                        unsafe { libc::kill(-(pid as i32), signal) };
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                }
                std::process::exit(1);
            }
        }
    });
    let start = Instant::now();
    let (mut passed, mut filtered) = (0, 0);
    for (name, case) in cases {
        if filter.as_ref().is_some_and(|f| !name.contains(f.as_str())) {
            filtered += 1;
            continue;
        }
        *running.lock().unwrap() = Some((name.to_string(), Instant::now()));
        case();
        *running.lock().unwrap() = None;
        // the case's Chrome processes are its own: none is left for the watchdog of a later case to stop
        CHILDREN.lock().unwrap().clear();
        println!("test {name} ... ok");
        passed += 1;
    }
    let secs = start.elapsed().as_secs_f64();
    let counts = format!("{passed} passed; 0 failed; 0 ignored; 0 measured; {filtered} filtered out");
    println!("\ntest result: ok. {counts}; finished in {secs:.2}s");
}

/// How the test server answers one request (`serve`).
pub enum Reply {
    /// 200 with this body.
    Body(Vec<u8>),
    /// 200 with this body, sent in eight parts with this pause before each.
    Slow(Vec<u8>, std::time::Duration),
    /// 200 claiming this many bytes, but sending only the body before closing.
    Cut(Vec<u8>, usize),
    NotFound,
}

/// The paths a `serve` server was asked for, in order.
pub type Asked = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// An HTTP server on 127.0.0.1 answering each GET as `reply(path)` says, on a thread per connection (Chrome opens
/// connections ahead of time and sends nothing on them, which would hold up the requests behind them). Its port, and
/// the paths asked for.
pub fn serve(reply: impl Fn(&str) -> Reply + Send + Sync + 'static) -> (u16, Asked) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Asked::default();
    let seen = asked.clone();
    let reply = std::sync::Arc::new(reply);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let (seen, reply) = (seen.clone(), reply.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                let Some(path) = line.split_whitespace().nth(1).map(String::from) else { return };
                // the rest of the request's head
                let mut header = String::new();
                while reader.read_line(&mut header).is_ok_and(|n| n > 2) {
                    header.clear();
                }
                seen.lock().unwrap().push(path.clone());
                let head = |status: &str, len: usize| {
                    format!("HTTP/1.1 {status}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n")
                };
                let _ = match reply(&path) {
                    Reply::Body(body) => {
                        stream.write_all(head("200 OK", body.len()).as_bytes()).and_then(|()| stream.write_all(&body))
                    }
                    Reply::Slow(body, pause) => {
                        let _ = stream.write_all(head("200 OK", body.len()).as_bytes());
                        let part = body.len().div_ceil(8).max(1);
                        body.chunks(part).try_for_each(|chunk| {
                            std::thread::sleep(pause);
                            stream.write_all(chunk)
                        })
                    }
                    Reply::Cut(body, claimed) => {
                        stream.write_all(head("200 OK", claimed).as_bytes()).and_then(|()| stream.write_all(&body))
                    }
                    Reply::NotFound => stream.write_all(head("404 Not Found", 0).as_bytes()),
                };
            });
        }
    });
    (port, asked)
}

// Fake Chrome for Testing downloads, for `cdp_chrome_cache` and `cdp_launch`.

/// An executable script at `dir/name`.
pub fn exe(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// A cached `chrome-headless-shell` of `version`, as an unpacked download lays it out.
pub fn cached(cache: &Path, version: &str) -> PathBuf {
    let dir = cache.join(version).join(format!("chrome-headless-shell-{}", peek::cdp::chrome::platform()));
    exe(&dir, "chrome-headless-shell", &format!("echo 'Google Chrome for Testing {version}'\n"))
}

/// A zip as Chrome for Testing serves it: `chrome-headless-shell-<platform>/chrome-headless-shell`, executable,
/// running `body`.
pub fn shell_zip(body: &str) -> Vec<u8> {
    use std::io::Write;
    let mut out = std::io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut out);
    let opts = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    let dir = format!("chrome-headless-shell-{}", peek::cdp::chrome::platform());
    zip.add_directory(format!("{dir}/"), opts).unwrap();
    zip.start_file(format!("{dir}/chrome-headless-shell"), opts).unwrap();
    zip.write_all(format!("#!/bin/sh\n{body}").as_bytes()).unwrap();
    // a second file, as the real one has many
    zip.start_file(format!("{dir}/LICENSE"), zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(&[b'x'; 4096]).unwrap();
    zip.finish().unwrap();
    out.into_inner()
}

pub fn answering_zip(version: &str) -> Vec<u8> {
    shell_zip(&format!("echo 'Google Chrome for Testing {version}'\n"))
}

/// The feed with Stable at `version`, its `chrome-headless-shell` for this platform at `/<version>/shell.zip`.
pub fn feed(port: u16, version: &str) -> Vec<u8> {
    let url = format!("http://127.0.0.1:{port}/{version}/shell.zip");
    let json = serde_json::json!({
        "timestamp": "2026-11-29T00:00:00.000Z",
        "channels": {"Stable": {"channel": "Stable", "version": version, "downloads": {
            "chrome-headless-shell": [
                {"platform": peek::cdp::chrome::platform(), "url": url},
                {"platform": "win64", "url": "x"}
            ]
        }}}
    });
    json.to_string().into_bytes()
}

/// A server whose feed names `version` and serves `zip` as its download.
pub fn server(version: &'static str, zip: Vec<u8>, slow: bool) -> (String, Asked) {
    let zip_path = format!("/{version}/shell.zip");
    let port = std::sync::Arc::new(std::sync::OnceLock::<u16>::new());
    let p = port.clone();
    let (bound, asked) = serve(move |path| match path {
        "/feed.json" => Reply::Body(feed(*p.get().unwrap(), version)),
        path if path == zip_path && slow => Reply::Slow(zip.clone(), std::time::Duration::from_millis(100)),
        path if path == zip_path => Reply::Body(zip.clone()),
        _ => Reply::NotFound,
    });
    port.set(bound).unwrap();
    (format!("http://127.0.0.1:{bound}/feed.json"), asked)
}

/// A test that needs a real Chrome found none: it is skipped with a line saying so, unless
/// `PEEK_TESTS_REQUIRE_CHROME=1` (CI on `ubuntu-latest`, which has Chrome), where a skip would hide a broken locator.
pub fn no_chrome(test: &str) {
    if std::env::var("PEEK_TESTS_REQUIRE_CHROME").is_ok_and(|v| v == "1") {
        panic!("{test}: no Chrome found, and PEEK_TESTS_REQUIRE_CHROME=1");
    }
    println!("{test}: skipped, no Chrome found");
}

