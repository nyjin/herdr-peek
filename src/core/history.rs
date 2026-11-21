//! Where Back goes: the reading positions left by following links to files.
use crate::base::geom::Viewport;
use crate::base::model::{Item, Mode};
use crate::core::document::Document;

/// A reading position: the item, its view and the row at the view's top.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub item: Item,
    pub mode: Mode,
    pub top: u64,
}

impl Place {
    /// Where the reader is now: the shown item, its view and the view's top row; `None` without an item.
    pub fn current(doc: &Document, vp: &Viewport) -> Option<Place> {
        Some(Place { item: doc.item.clone()?, mode: doc.mode, top: vp.view_top })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    places: Vec<Place>,
}

impl History {
    pub fn push(&mut self, place: Place) {
        self.places.push(place);
    }

    /// The last place left, to go back to.
    pub fn pop(&mut self) -> Option<Place> {
        self.places.pop()
    }

    /// Nothing to go back to: the bar shows no Back.
    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }
}
