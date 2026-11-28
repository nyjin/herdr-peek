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
/// a peek run would start a clipboard watcher for that herdr.
const HERDR_VARS: [&str; 6] =
    ["HERDR_PANE_ID", "HERDR_BIN_PATH", "HERDR_SOCKET_PATH", "HERDR_PLUGIN_CLICKED_URL", "PEEK_HERDR", "PEEK_OPEN"];

/// The `peek` binary without `HERDR_VARS`. Each child gets its own environment: the test process's is shared by
/// every test thread.
pub fn peek_command() -> Command {
    let mut cmd = Command::new(PEEK);
    for key in HERDR_VARS {
        cmd.env_remove(key);
    }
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

/// The cases of a test file that runs without the harness (`harness = false`), on the main thread, in order: on
/// Linux Chrome may only be started from there (`cdp::launch`). A case that panics fails the run; one that has not
/// finished within `bound` ends it with a failure. An argument that is no flag runs only the cases whose names hold
/// it. Prints a summary in the harness's form, which `scripts/test-linux.sh` counts.
/// Process groups the watchdog of `main_thread_tests` stops before it ends a run: a case's Chrome and its helpers,
/// which on macOS nothing else would stop (no `PR_SET_PDEATHSIG` there).
static CHILDREN: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// Have the watchdog stop the process group led by `pid` (asked to end, then killed) if it ends the run.
pub fn kill_on_timeout(pid: u32) {
    CHILDREN.lock().unwrap().push(pid);
}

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
        println!("test {name} ... ok");
        passed += 1;
    }
    let secs = start.elapsed().as_secs_f64();
    let counts = format!("{passed} passed; 0 failed; 0 ignored; 0 measured; {filtered} filtered out");
    println!("\ntest result: ok. {counts}; finished in {secs:.2}s");
}
