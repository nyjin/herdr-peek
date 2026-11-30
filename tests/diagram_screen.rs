//! The `peek: diagrams` screen's model (`services::diagram_screen`): its rows, the keys and what Enter applies.
use peek::services::diagram_screen::{Apply, Screen, ScreenKey};
use peek::services::renderers::{Kind, State, States};

fn screen() -> Screen {
    Screen::new(States([State::Ready, State::Off, State::Off, State::Pending]), [None, None, None, None])
}

#[test]
fn rows_show_box_version_size_and_state() {
    let lines = screen().lines();
    for row in [
        "[x] Mermaid    12.4.0   5.5 MB   installed",
        "[ ] Graphviz   3.31.0   1.3 MB",
        "[ ] D2          0.2.0   4.9 MB",
        "[x] Math       0.19.1   0.5 MB   update pending",
    ] {
        assert!(lines.iter().any(|l| l == row), "{row:?} in {lines:#?}");
    }
    // why the last update failed, on its row
    let s = Screen::new(States([State::Off, State::Off, State::Off, State::Pending]), [
        None,
        None,
        None,
        Some("offline".into()),
    ]);
    assert!(s.lines().iter().any(|l| l == "[x] Math       0.19.1   0.5 MB   update pending: offline"), "{:#?}", s.lines());
}

#[test]
fn space_ticks_and_enter_applies() {
    let mut s = screen();
    for key in [ScreenKey::Down, ScreenKey::Toggle, ScreenKey::Up, ScreenKey::Toggle] {
        assert_eq!(s.key(key), None);
    }
    let applied = s.key(ScreenKey::Apply);
    assert_eq!(applied, Some(Apply { install: vec![Kind::Graphviz], remove: vec![Kind::Mermaid] }));
    assert!(!s.closed());
}

#[test]
fn close_without_changes_applies_nothing() {
    let mut s = screen();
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
