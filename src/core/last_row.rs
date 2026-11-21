//! The pane's last row and who owns it: a toast, the status row (the destination of the link under the pointer), or
//! the page. The page gives the row up to a toast, and to the status row unless the button is held; only a toast
//! limits how far the page scrolls.
use crate::base::geom::Geometry;
use crate::core::FIRST_ROW;

/// A toast on the last row until its time is up or it is clicked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub text: String,
    pub id: u64,
}

/// Who draws on the last row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Page,
    Toast,
    Status,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LastRow {
    pub toast: Option<Toast>,
    /// The next toast's id. Ids never repeat, so an earlier toast's timer never ends a later one.
    pub next_id: u64,
    /// The link under the pointer.
    pub status: Option<String>,
}

impl LastRow {
    /// Show a toast; its id, for its timer.
    pub fn show_toast(&mut self, text: String) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.toast = Some(Toast { text, id });
        id
    }

    /// A toast's time is up: it ends if it is still the one shown. True when it ended.
    pub fn end_toast_if(&mut self, id: u64) -> bool {
        let ends = self.toast.as_ref().is_some_and(|t| t.id == id);
        if ends {
            self.toast = None;
        }
        ends
    }

    /// The toast, else the status row while the button is not held (`held`), else the page.
    pub fn owner(&self, held: bool) -> Owner {
        if self.toast.is_some() {
            Owner::Toast
        } else if self.status.is_some() && !held {
            Owner::Status
        } else {
            Owner::Page
        }
    }

    /// Rows the page shows: all below row 1, but the last while a toast or the status row owns it.
    pub fn view_rows(&self, g: &Geometry, held: bool) -> u32 {
        let last = (self.owner(held) != Owner::Page) as u16;
        g.rows.saturating_sub(FIRST_ROW - 1 + last).max(1) as u32
    }

    /// Rows that limit how far the page scrolls: all below row 1, but the last while a toast stands there. The status
    /// row does not count, so its coming, going or giving way to a held button never moves the page; at the
    /// document's end the last row may stay under its pill.
    pub fn scroll_rows(&self, g: &Geometry) -> u32 {
        let toast = self.toast.is_some() as u16;
        g.rows.saturating_sub(FIRST_ROW - 1 + toast).max(1) as u32
    }
}
