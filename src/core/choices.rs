//! The choice list: the files a click matched, shown for the reader to pick one with a digit. While it stands, the
//! page under it is inert.
use crate::base::model::Item;
use crate::core::document::Document;
use crate::core::last_row::LastRow;
use crate::core::pointer::Pointer;
use crate::core::selection::Selection;
use crate::core::tiles::Tiles;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices {
    pub items: Vec<Item>,
}

impl Choices {
    pub fn standing(&self) -> bool {
        !self.items.is_empty()
    }
}

/// A page opens, whichever way: an item, a digit, a toggle, a reload, Back, a file change, or a link's reload, which
/// fetches again without `open_now`. The list, if it stood, is done (decision 9), and the view goes to `keep_top` once
/// the page is loaded.
pub fn page_opens(choices: &mut Choices, doc: &mut Document, keep_top: Option<u64>) {
    choices.items.clear();
    doc.keep_top = keep_top;
}

/// The list shows (several files matched). It covers the page and takes its place, as a page loading does: the page
/// is unloaded, so nothing draws, captures or runs pointer scripts until another page opens; and nothing the pointer
/// did on it stands: its waiting scripts, the status row and the selection (decision 7). It starts a new page epoch
/// (`core::begin_page`) and moves the open token on (`Document::begin_open`), so nothing begun before it (a fetch, a
/// load, a start-up retry, a relayout) replaces it when it finishes late (decision 8). The caller drops the file
/// watcher and writes the list.
pub fn show(
    items: Vec<Item>,
    choices: &mut Choices,
    doc: &mut Document,
    tiles: &mut Tiles,
    pointer: &mut Pointer,
    last: &mut LastRow,
    sel: &mut Selection,
) {
    choices.items = items;
    doc.title = "Choose a file".into();
    doc.loaded = false;
    pointer.jobs.clear();
    last.status = None;
    sel.clear();
    crate::core::begin_page(doc, tiles);
    doc.begin_open();
}
