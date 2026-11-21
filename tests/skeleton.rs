//! The fixed interfaces hold together: every herdr action is reachable, and the binary explains its usage.
use peek::cli::link::ACTIONS;
use peek::services::widgets::{bar_items, more_items};
use std::process::Command;

#[test]
fn every_action_has_a_bar_item_or_key() {
    // the bar in both views, with Back (shown after following a link), and the zoom row
    let rows = bar_items(false, true).into_iter().chain(bar_items(true, true)).chain(more_items());
    let clickable: Vec<&str> = rows.map(|b| b.action).collect();
    for action in ACTIONS {
        assert!(clickable.contains(&action), "{action} unreachable");
    }
}

#[test]
fn binary_prints_usage() {
    let out = Command::new(env!("CARGO_BIN_EXE_peek")).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Usage: peek"));
}
