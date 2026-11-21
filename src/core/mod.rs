//! The core layer: the viewer's platform-neutral state and rules, built on `services` and `base`. Nothing here
//! calls a platform API, a global or the clock.
pub mod choices;
pub mod document;
pub mod history;
pub mod last_row;
pub mod lock;
pub mod pointer;
pub mod row1;
pub mod selection;
pub mod theme_state;
pub mod tiles;

/// The page's first terminal row: row 1 is the bar, the zoom row or the find row.
pub const FIRST_ROW: u16 = 2;

/// A new page epoch, the one method that moves both: the load's `marker` (a reply about an older load is stale) and
/// the tiles' `generation` (no tile of the old page is reused). A relayout moves only the generation
/// (`Tiles::invalidate`). Returns the new marker.
pub fn begin_page(doc: &mut document::Document, tiles: &mut tiles::Tiles) -> u64 {
    tiles.invalidate();
    doc.begin_load()
}
