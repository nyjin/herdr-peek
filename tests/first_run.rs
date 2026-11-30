//! The first pane focus after peek is installed or updated (`peek watch --ensure`, `cli::settings::first_run`): peek
//! writes its default key once, then opens the settings screen once, and records it only when the screen opened, so
//! select to open reads nothing before its notice and is never left silently off. herdr is the fake
//! (`tests/fixtures/fake_herdr.sh`); the state folder and herdr's config folder are the test's.
mod common;

use peek::cli::watch::select_active;
use peek::services::state::mark_notice_shown;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

struct Run {
    _tmp: common::Temp,
    state: PathBuf,
    log: PathBuf,
    env: Vec<(String, String)>,
}

fn setup() -> Run {
    let tmp = common::Temp::new();
    let root = tmp.root.clone();
    // a copy beside the test data: PEEK_HERDR is split on whitespace, and the checkout's path may hold spaces
    let fake = root.join("fake_herdr.sh");
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_herdr.sh"), &fake).unwrap();
    let (state, log) = (root.join("state"), root.join("calls.log"));
    let env = vec![
        ("PEEK_HERDR".into(), format!("sh {}", fake.display())),
        ("FAKE_LOG".into(), log.display().to_string()),
        ("PEEK_STATE_DIR".into(), state.display().to_string()),
        ("XDG_CONFIG_HOME".into(), root.join("config").display().to_string()),
        ("HOME".into(), root.join("home").display().to_string()),
    ];
    Run { _tmp: tmp, state, log, env }
}

impl Run {
    fn ensure(&self, extra: &[(&str, &str)]) -> Output {
        let mut cmd = common::peek_command();
        cmd.args(["watch", "--ensure"]);
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        for (k, v) in extra {
            cmd.env(k, v);
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        out
    }

    /// herdr's calls, each as its words joined by spaces.
    fn calls(&self) -> Vec<String> {
        let log = fs::read_to_string(&self.log).unwrap_or_default();
        log.lines().map(|l| l.replace('\u{1f}', " ").trim().to_string()).collect()
    }

    /// Every `plugin pane open` call, refused ones too.
    fn opens(&self) -> Vec<String> {
        self.calls().into_iter().filter(|c| c.starts_with("plugin pane open")).collect()
    }

    fn noticed(&self) -> bool {
        self.state.join("notice.json").exists()
    }
}

#[test]
fn failed_open_records_nothing_and_retries() {
    let run = setup();
    run.ensure(&[("FAKE_REFUSE_OPEN", "1")]);
    assert_eq!(run.opens().len(), 2, "popup, then overlay: {:?}", run.calls());
    assert!(!run.noticed(), "nothing recorded while the screen could not open");
    run.ensure(&[]);
    let opens = run.opens();
    assert_eq!(opens.len(), 3, "{opens:?}");
    assert!(opens[2].contains("--entrypoint settings-first"), "{opens:?}");
    assert!(run.noticed());
}

#[test]
fn shown_once() {
    let run = setup();
    run.ensure(&[]);
    run.ensure(&[]);
    assert_eq!(run.opens().len(), 1, "{:?}", run.calls());
    assert!(run.state.join("diagrams.json").exists(), "one showing covers the diagrams offer too");
}

#[test]
fn key_written_before_the_screen_opens() {
    let run = setup();
    run.ensure(&[]);
    let calls = run.calls();
    let check = calls.iter().position(|c| c == "config check").expect("config check");
    let open = calls.iter().position(|c| c.starts_with("plugin pane open")).expect("the screen");
    assert!(check < open, "{calls:?}");
}

#[test]
fn opening_the_screen_by_hand_counts() {
    let run = setup();
    mark_notice_shown(&run.state);
    run.ensure(&[]);
    assert!(run.opens().is_empty(), "{:?}", run.calls());
    assert!(run.calls().iter().any(|c| c == "config check"), "the key is still written: {:?}", run.calls());
}

#[test]
fn select_to_open_waits_for_the_notice() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    assert!(!select_active(&state), "on, but its notice not shown yet");
    mark_notice_shown(&state);
    assert!(select_active(&state));
    fs::write(state.join("select"), "off").unwrap();
    assert!(!select_active(&state), "shown, but off");
}
