//! Where Back goes: the reading positions left by following links to files.
use crate::base::model::{Item, Mode};

/// A reading position: the item, its view and the row at the view's top.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub item: Item,
    pub mode: Mode,
    pub top: u64,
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
