//! Fixtures shared by the test files: temporary folders and git repositories, files written into them, a path
//! resolution context, colours, and the `peek` binary with a clean environment. Each test file uses what it needs.
#![allow(dead_code)]
use peek::base::color::Rgb;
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
