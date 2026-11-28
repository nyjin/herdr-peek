//! The fixed interfaces hold together: every herdr action is reachable, and the binary explains its usage.
mod common;

use peek::base::model::Action;
use peek::services::widgets::{bar_items, more_items};

#[test]
fn every_action_has_a_bar_item_or_key() {
    // the bar in both views, with Back (shown after following a link), and the zoom row
    let rows = bar_items(false, true).into_iter().chain(bar_items(true, true)).chain(more_items());
    let clickable: Vec<Action> = rows.map(|b| b.action).collect();
    for action in Action::COMMANDS {
        assert!(clickable.contains(&action), "{action:?} unreachable");
    }
}

#[test]
fn binary_prints_usage() {
    let out = common::peek_command().output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Usage: peek"));
}

#[test]
fn auth_is_not_a_command() {
    let out = common::peek_command().args(["auth", "github"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let usage = String::from_utf8_lossy(&out.stderr);
    assert!(usage.contains("Usage: peek") && !usage.contains("auth"), "{usage}");
}
