//! The state folder (state and viewer files, the zoom preference) and the private /tmp layout.
use peek::base::model::{Mode, ViewState};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const SRC: &str = "w1:p1";

/// A folder name no other test run uses, removed again by the guard.
struct TmpProject(String, PathBuf);

impl TmpProject {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let name = format!("peek-test-{tag}-{}-{nanos}", std::process::id());
        let uid = unsafe { libc::getuid() };
        let dir = PathBuf::from(format!("/tmp/peek-{uid}")).join(&name);
        TmpProject(name, dir)
    }
}

impl Drop for TmpProject {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.1);
        let _ = fs::remove_dir_all(&self.1);
    }
}

fn mode_of(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn session_dir_is_private() {
    let project = TmpProject::new("ok");
    let dir = peek::services::state::session_dir(&project.0, "s1").unwrap();
    assert_eq!(dir, project.1.join("s1"));
    for path in [dir.parent().unwrap().parent().unwrap(), &project.1, &dir] {
        assert_eq!(mode_of(path), 0o700, "{}", path.display());
    }
    for sub in ["pages", "browser", "screenshots"] {
        assert_eq!(mode_of(&dir.join(sub)), 0o700, "{sub}");
    }
    // Again, with a folder someone loosened: still fine, tightened back.
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(peek::services::state::session_dir(&project.0, "s1").unwrap(), dir);
    assert_eq!(mode_of(&dir), 0o700);

    let elsewhere = tempfile::tempdir().unwrap();
    let linked = TmpProject::new("link");
    fs::create_dir_all(&linked.1).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), linked.1.join("s1")).unwrap();
    assert!(peek::services::state::session_dir(&linked.0, "s1").is_err());
    let whole = TmpProject::new("whole");
    std::os::unix::fs::symlink(elsewhere.path(), &whole.1).unwrap();
    assert!(peek::services::state::session_dir(&whole.0, "s1").is_err());
    assert!(fs::read_dir(elsewhere.path()).unwrap().next().is_none(), "wrote through a link");

    assert!(peek::services::state::session_dir("..", "s1").is_err());
    assert!(peek::services::state::session_dir(&project.0, "a/b").is_err());
}

#[test]
fn project_name_matches_claude() {
    assert_eq!(peek::services::state::project_name(Path::new("/Users/a/src/x.y")), "-Users-a-src-x-y");
    assert_eq!(peek::services::state::project_name(Path::new("/Users/a/my_dir 2")), "-Users-a-my-dir-2");
}

/// The tests below set PEEK_STATE_DIR in this process; they take turns.
static STATE_ENV: Mutex<()> = Mutex::new(());

fn with_state_dir(run: impl FnOnce(&Path)) {
    let _turn = STATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("state");
    std::env::set_var("PEEK_STATE_DIR", &dir);
    run(&dir);
    std::env::remove_var("PEEK_STATE_DIR");
}

#[test]
fn zoom_is_remembered_and_clamped() {
    with_state_dir(|_| {
        assert_eq!(peek::services::state::zoom(), 100);
        peek::services::state::set_zoom(130).unwrap();
        assert_eq!(peek::services::state::zoom(), 130);
        peek::services::state::set_zoom(500).unwrap();
        assert_eq!(peek::services::state::zoom(), 200);
        peek::services::state::set_zoom(10).unwrap();
        assert_eq!(peek::services::state::zoom(), 50);
    });
}

#[test]
fn state_and_viewer_files() {
    with_state_dir(|dir| {
        use peek::services::state::*;
        assert_eq!(state_dir(), dir);
        assert_eq!(read_state(SRC), None);
        let st = ViewState { seq: 1_800_000_000_000_000_000, items: vec![], mode: Mode::Source, command: Some("back".into()) };
        write_state(SRC, &st).unwrap();
        assert_eq!(read_state(SRC), Some(st));
        let leftovers: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(leftovers, vec![std::ffi::OsString::from(format!("{SRC}.json"))]);

        assert_eq!(viewer_of(SRC), None);
        assert_eq!(source_of_viewer("w1:p9"), None);
        set_viewer(SRC, "w1:p9").unwrap();
        assert_eq!(viewer_of(SRC).as_deref(), Some("w1:p9"));
        assert_eq!(source_of_viewer("w1:p9").as_deref(), Some(SRC));
        assert_eq!(source_of_viewer(SRC), None);
    });
    // Without PEEK_STATE_DIR: under the home folder.
    let _turn = STATE_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let home = std::env::var("HOME").unwrap();
    assert_eq!(peek::services::state::state_dir(), Path::new(&home).join(".local/state/peek"));
}
