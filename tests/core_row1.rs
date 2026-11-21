//! Row 1's state: which row shows, where the find row goes back to, and the item under the pointer.
use peek::base::model::Action;
use peek::core::row1::{zoom_for, Back, Row1, Row1State, ZOOM_STEP};
use peek::services::state::{ZOOM_DEFAULT, ZOOM_MAX, ZOOM_MIN};

#[test]
fn find_opened_from_more_returns_to_more() {
    let mut r = Row1State::default();
    r.open_more();
    r.open_find();
    assert!(matches!(r.row, Row1::Find { back_to: Back::More, .. }), "{:?}", r.row);
    r.close_find();
    assert_eq!(r.row, Row1::More);
    // from the bar, back to the bar
    let mut r = Row1State::default();
    r.open_find();
    assert!(matches!(r.row, Row1::Find { back_to: Back::Bar, .. }), "{:?}", r.row);
    r.close_find();
    assert_eq!(r.row, Row1::Bar);
    // an open find row keeps its query when asked to open again
    let mut r = Row1State::default();
    r.open_find();
    r.find_mut().unwrap().q.text = "agent".into();
    r.open_find();
    assert_eq!(r.find().unwrap().q.text, "agent");
}

#[test]
fn every_row_switch_resets_hover() {
    let hovered = |r: &mut Row1State| {
        r.set_hover(Some(2));
        assert_eq!(r.hover, Some(2));
    };
    let mut r = Row1State::default();
    hovered(&mut r);
    r.open_more();
    assert_eq!(r.hover, None, "bar to zoom row");
    hovered(&mut r);
    r.open_find();
    assert_eq!(r.hover, None, "zoom row to find row");
    hovered(&mut r);
    r.close_find();
    assert_eq!(r.hover, None, "find row back to the zoom row");
    hovered(&mut r);
    r.close_more();
    assert_eq!((r.row.clone(), r.hover), (Row1::Bar, None), "zoom row to bar");
    // set_hover tells whether it changed, so the row is drawn again only then
    assert!(r.set_hover(Some(1)) && !r.set_hover(Some(1)) && r.set_hover(None));
    // closing a find row that is not open is no switch: the bar keeps the item under the pointer (a page opening
    // closes the find row, and Reload or Source from the bar opens a page)
    hovered(&mut r);
    r.close_find();
    assert_eq!((r.row.clone(), r.hover), (Row1::Bar, Some(2)));
}

#[test]
fn zoom_steps_use_the_state_limits() {
    assert_eq!((ZOOM_MIN, ZOOM_DEFAULT, ZOOM_MAX, ZOOM_STEP), (50, 100, 200, 10));
    assert_eq!(zoom_for(Action::ZoomIn, 100), Some(110));
    assert_eq!(zoom_for(Action::ZoomIn, ZOOM_MAX - 5), Some(ZOOM_MAX));
    assert_eq!(zoom_for(Action::ZoomIn, ZOOM_MAX), Some(ZOOM_MAX));
    assert_eq!(zoom_for(Action::ZoomOut, 100), Some(90));
    assert_eq!(zoom_for(Action::ZoomOut, ZOOM_MIN + 5), Some(ZOOM_MIN));
    assert_eq!(zoom_for(Action::ZoomOut, ZOOM_MIN), Some(ZOOM_MIN));
    assert_eq!(zoom_for(Action::ZoomReset, 170), Some(ZOOM_DEFAULT));
    assert_eq!(zoom_for(Action::Reload, 170), None);
}
