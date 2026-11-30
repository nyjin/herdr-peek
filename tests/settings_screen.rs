//! The `peek: settings` screen's model (`services::settings_screen`): the General section (the open-a-path key, select
//! to open) and the Diagrams section's rows, the keys and what Enter applies.
use peek::services::renderers::{Kind, State, States};
use peek::services::settings_screen::{Apply, General, KeyShown, Screen, ScreenKey, Start};

fn general() -> General {
    General { select_available: true, select_on: true, key: KeyShown::Bound(vec!["prefix+f".into()]), key_added: false }
}

fn states() -> States {
    States([State::Ready, State::Off, State::Off, State::Pending])
}

fn screen(general: General, start: Start) -> Screen {
    Screen::new(general, states(), [None, None, None, None], start)
}

/// The General section's lines, from its header to the blank line before the Diagrams header.
fn general_lines(s: &Screen) -> Vec<String> {
    let lines = s.lines();
    let end = lines.iter().position(|l| l == "Diagrams").unwrap() - 1;
    lines[..end].to_vec()
}

#[test]
fn the_general_section_says_what_each_setting_does() {
    let lines = general_lines(&screen(general(), Start::General));
    let expected = [
        "General",
        "[•] Open a path on screen                          key: prefix+f",
        "    Lists the paths in the focused pane; pick one to open it.",
        "    To change the key, edit [[keys.command]] in herdr's config.toml.",
        "",
        "[x] Select to open",
        "    Opens a path you select in a pane. peek reads the text of each",
        "    new copy to check it, skips copies password managers mark, and",
        "    stores nothing.",
    ];
    assert_eq!(lines, expected);
}

#[test]
fn the_key_row_says_whether_peek_added_the_key_or_there_is_none() {
    let added = General { key_added: true, ..general() };
    let lines = general_lines(&screen(added, Start::General));
    assert_eq!(lines[3], "    Added to herdr's config.toml; edit [[keys.command]] there to change it.");

    let two = General { key: KeyShown::Bound(vec!["prefix+f".into(), "alt+o".into()]), ..general() };
    assert!(general_lines(&screen(two, Start::General))[1].ends_with("key: prefix+f, alt+o"));

    let none = General { key: KeyShown::NoKey, ..general() };
    let lines = general_lines(&screen(none, Start::General));
    assert!(lines[1].ends_with("key: no key"), "{lines:#?}");
    assert_eq!(lines[3], "    Bind one with [[keys.command]] in herdr's config.toml.");
}

#[test]
fn select_to_open_off_shows_an_empty_box() {
    let off = General { select_on: false, ..general() };
    assert!(general_lines(&screen(off, Start::General)).contains(&"[ ] Select to open".to_string()));
}

#[test]
fn where_there_is_no_clipboard_select_to_open_cannot_be_ticked() {
    let none = General { select_available: false, ..general() };
    let mut s = screen(none, Start::General);
    let lines = general_lines(&s);
    assert_eq!(lines.last().unwrap(), "Select to open: not available here (no clipboard of yours to watch)");
    // the cursor starts on the first renderer, and never reaches the General section
    assert!(s.lines()[s.cursor_line()].starts_with("[x] Mermaid"), "{:#?}", s.lines());
    s.key(ScreenKey::Up);
    assert!(s.lines()[s.cursor_line()].starts_with("[x] Mermaid"));
    s.key(ScreenKey::Toggle);
    assert_eq!(s.key(ScreenKey::Apply), Some(Apply { select: None, install: vec![], remove: vec![Kind::Mermaid] }));
}

#[test]
fn the_cursor_starts_on_select_to_open_and_skips_the_key_row() {
    let mut s = screen(general(), Start::General);
    assert_eq!(s.lines()[s.cursor_line()], "[x] Select to open");
    s.key(ScreenKey::Up);
    assert_eq!(s.lines()[s.cursor_line()], "[x] Select to open", "the [•] row is not a stop");
    s.key(ScreenKey::Down);
    assert!(s.lines()[s.cursor_line()].starts_with("[x] Mermaid"));
}

#[test]
fn unticking_select_to_open_applies_off() {
    let mut s = screen(general(), Start::General);
    assert_eq!(s.key(ScreenKey::Toggle), None);
    assert_eq!(s.lines()[s.cursor_line()], "[ ] Select to open");
    assert_eq!(s.key(ScreenKey::Apply), Some(Apply { select: Some(false), install: vec![], remove: vec![] }));
}

#[test]
fn the_diagrams_start_puts_the_cursor_on_the_first_renderer() {
    let s = screen(general(), Start::Diagrams);
    assert!(s.lines()[s.cursor_line()].starts_with("[x] Mermaid"));
}

#[test]
fn rows_show_box_version_size_and_state() {
    let lines = screen(general(), Start::Diagrams).lines();
    assert!(lines.contains(&"Diagrams".to_string()));
    for row in [
        "[x] Mermaid    12.4.0   5.5 MB   installed",
        "[ ] Graphviz   3.31.0   1.3 MB",
        "[ ] D2          0.2.0   4.9 MB",
        "[x] Math       0.19.1   0.5 MB   update pending",
    ] {
        assert!(lines.iter().any(|l| l == row), "{row:?} in {lines:#?}");
    }
    assert_eq!(lines.last().unwrap(), "Space: tick   Enter: apply   q: close");
    // why the last update failed, on its row
    let s = Screen::new(general(), States([State::Off, State::Off, State::Off, State::Pending]), [
        None,
        None,
        None,
        Some("offline".into()),
    ], Start::Diagrams);
    assert!(s.lines().iter().any(|l| l == "[x] Math       0.19.1   0.5 MB   update pending: offline"), "{:#?}", s.lines());
}

#[test]
fn space_ticks_and_enter_applies() {
    let mut s = screen(general(), Start::Diagrams);
    for key in [ScreenKey::Down, ScreenKey::Toggle, ScreenKey::Up, ScreenKey::Toggle] {
        assert_eq!(s.key(key), None);
    }
    let applied = s.key(ScreenKey::Apply);
    assert_eq!(applied, Some(Apply { select: None, install: vec![Kind::Graphviz], remove: vec![Kind::Mermaid] }));
    assert!(!s.closed());
}

#[test]
fn close_without_changes_applies_nothing() {
    let mut s = screen(general(), Start::General);
    assert_eq!(s.key(ScreenKey::Close), None);
    assert!(s.closed());
}

#[test]
fn the_offer_is_made_once() {
    use peek::services::state::{claim_diagrams_offer, mark_diagrams_offered, release_diagrams_offer};
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    assert!(claim_diagrams_offer(&state), "the first viewer to ask gets it");
    // kept as JSON beside peek's other state, so it lasts across viewers, restarts and updates
    let record: serde_json::Value = serde_json::from_slice(&std::fs::read(state.join("diagrams.json")).unwrap()).unwrap();
    assert_eq!(record["offered"], true);
    assert!(!claim_diagrams_offer(&state), "never again");
    // a popup that could not open gives the claim back
    release_diagrams_offer(&state);
    assert!(claim_diagrams_offer(&state));
    // someone who opened the screen themselves is never offered it
    let other = dir.path().join("other");
    mark_diagrams_offered(&other);
    assert!(!claim_diagrams_offer(&other));
}

#[test]
fn the_notice_is_recorded_once_shown() {
    use peek::services::state::{mark_notice_shown, notice_shown};
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    assert!(!notice_shown(&state));
    mark_notice_shown(&state);
    assert!(notice_shown(&state));
    let record: serde_json::Value = serde_json::from_slice(&std::fs::read(state.join("notice.json")).unwrap()).unwrap();
    assert_eq!(record["shown"], true);
}
