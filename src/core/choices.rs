//! The choice list: the files a click matched, shown for the reader to pick one with a digit. While it stands, the
//! page under it is inert.
use crate::base::model::Item;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices {
    pub items: Vec<Item>,
}

impl Choices {
    pub fn standing(&self) -> bool {
        !self.items.is_empty()
    }
}
