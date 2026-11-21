//! The pane's size from the terminal.
#![cfg(unix)]
use peek::unix::tty::geometry;

#[test]
fn geometry_without_pixels_falls_back() {
    // under cargo test stdout is not a terminal: no size at all
    let g = geometry();
    assert_eq!((g.cell_w, g.cell_h), (8, 18));
    assert!(g.cols > 0 && g.rows > 0);
}
