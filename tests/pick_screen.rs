//! The "Open a path on screen" pick list (`services::pick_screen`): numbered rows, a digit or Enter opens, `q` closes.
use peek::services::pick_screen::{Pick, PickKey};

fn pick() -> Pick {
    Pick::new(vec!["~/src/a.md".into(), "~/src/b.rs:12".into(), "/etc/c.conf".into()])
}

#[test]
fn a_digit_opens_its_row() {
    assert_eq!(pick().key(PickKey::Digit(2)), Some(1));
    assert_eq!(pick().key(PickKey::Digit(4)), None, "no fourth row");
}

#[test]
fn enter_opens_the_cursors_row() {
    let mut p = pick();
    assert_eq!(p.key(PickKey::Down), None);
    assert_eq!(p.key(PickKey::Down), None);
    assert_eq!(p.key(PickKey::Down), None, "the cursor stops at the last row");
    assert_eq!(p.key(PickKey::Enter), Some(2));
    assert_eq!(p.key(PickKey::Up), None);
    assert_eq!(p.key(PickKey::Enter), Some(1));
}

#[test]
fn close_opens_nothing() {
    let mut p = pick();
    assert_eq!(p.key(PickKey::Close), None);
    assert!(p.closed());
}

#[test]
fn rows_are_numbered_and_the_keys_said() {
    let lines = pick().lines();
    assert_eq!(lines[..3], ["1  ~/src/a.md", "2  ~/src/b.rs:12", "3  /etc/c.conf"]);
    assert_eq!(lines.last().unwrap(), "\u{2191}\u{2193} move \u{b7} Enter or 1-9 open \u{b7} q close");
}

#[test]
fn a_long_path_keeps_its_file_name_and_line() {
    let long = "~/src/herdr-peek/.worktrees/privacy-settings/src/services/settings_screen.rs:12";
    let lines = Pick::new(vec![long.into()]).lines_within(40);
    assert!(lines[0].starts_with("1  ~/src/"), "{lines:?}");
    assert!(lines[0].ends_with("/settings_screen.rs:12"), "{lines:?}");
    assert!(peek::base::text::display_width(&lines[0]) <= 40, "{lines:?}");
}
