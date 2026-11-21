//! Row 1's state: which row shows (the bar, the zoom row behind its `…`, or the find row, which goes back to the row
//! it was opened from), the item under the pointer, the column ranges of the row's items, and the find field's caret.
//! Every switch between rows forgets the item under the pointer: the items moved.
use crate::base::model::{Action, FindQuery};
use crate::services::state::{ZOOM_DEFAULT, ZOOM_MAX, ZOOM_MIN};
use crate::services::widgets::{self, BarItem};

/// One step of the zoom row's zoom out and zoom in, in percent.
pub const ZOOM_STEP: u32 = 10;

/// The find row's query and where it stands: the matches the page reported and the current one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Find {
    pub q: FindQuery,
    pub count: i64,
    pub index: i64,
}

/// The row the find row goes back to when it closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back {
    Bar,
    More,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row1 {
    Bar,
    More,
    Find { find: Find, back_to: Back },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row1State {
    pub row: Row1,
    /// The item under the pointer, an index into the row that shows.
    pub hover: Option<usize>,
    /// The column ranges of the items the row shows now.
    pub ranges: Vec<(u16, u16)>,
    /// Where the terminal cursor stands while the find field takes typing.
    pub caret: Option<u16>,
}

impl Default for Row1State {
    fn default() -> Row1State {
        Row1State { row: Row1::Bar, hover: None, ranges: Vec::new(), caret: None }
    }
}

impl Row1State {
    /// Open the find row over the bar or the zoom row, which it goes back to; an open find row stays as it is.
    pub fn open_find(&mut self) {
        let back_to = match self.row {
            Row1::Bar => Back::Bar,
            Row1::More => Back::More,
            Row1::Find { .. } => return,
        };
        self.row = Row1::Find { find: Find::default(), back_to };
        self.hover = None;
    }

    /// Close the find row: the row it was opened from shows again. Without a find row nothing changes, the item under
    /// the pointer included.
    pub fn close_find(&mut self) {
        if let Row1::Find { back_to, .. } = self.row {
            self.row = match back_to {
                Back::Bar => Row1::Bar,
                Back::More => Row1::More,
            };
            self.hover = None;
        }
    }

    /// Open the zoom row; while the find row shows, it is where the find row goes back to.
    pub fn open_more(&mut self) {
        match &mut self.row {
            Row1::Find { back_to, .. } => *back_to = Back::More,
            row => *row = Row1::More,
        }
        self.hover = None;
    }

    /// Leave the zoom row for the bar; while the find row shows, the bar is where it goes back to.
    pub fn close_more(&mut self) {
        match &mut self.row {
            Row1::Find { back_to, .. } => *back_to = Back::Bar,
            row => *row = Row1::Bar,
        }
        self.hover = None;
    }

    /// The item under the pointer; whether it changed (the row is drawn again then).
    pub fn set_hover(&mut self, hover: Option<usize>) -> bool {
        std::mem::replace(&mut self.hover, hover) != hover
    }

    pub fn find(&self) -> Option<&Find> {
        match &self.row {
            Row1::Find { find, .. } => Some(find),
            _ => None,
        }
    }

    pub fn find_mut(&mut self) -> Option<&mut Find> {
        match &mut self.row {
            Row1::Find { find, .. } => Some(find),
            _ => None,
        }
    }

    /// The items of the row that shows: the bar's depend on the view (`showing_source`) and on Back (`can_go_back`).
    pub fn items(&self, showing_source: bool, can_go_back: bool) -> Vec<BarItem> {
        match self.row {
            Row1::Bar => widgets::bar_items(showing_source, can_go_back),
            Row1::More => widgets::more_items(),
            Row1::Find { .. } => widgets::find_items(),
        }
    }

    /// The index of the item at column `col` of the row that shows.
    pub fn item_at(&self, col: u16) -> Option<usize> {
        self.ranges.iter().position(|(a, b)| (*a..=*b).contains(&col))
    }

    /// Draw the row that shows (the bar with `title`, the zoom row with `zoom`, or the find row) `cols` wide; keeps
    /// its items' ranges and its caret.
    pub fn render(&mut self, title: &str, showing_source: bool, can_go_back: bool, zoom: u32, cols: u16) -> String {
        let out = match &self.row {
            Row1::Find { find, .. } => widgets::render_find(&find.q, find.count, find.index, cols, self.hover),
            Row1::More => {
                let (text, ranges) = widgets::render_more(title, zoom, cols, self.hover);
                widgets::RowOut { text, ranges, caret: None }
            }
            Row1::Bar => {
                let (text, ranges) = widgets::render_bar(title, showing_source, can_go_back, cols, self.hover);
                widgets::RowOut { text, ranges, caret: None }
            }
        };
        self.ranges = out.ranges;
        self.caret = out.caret;
        out.text
    }
}

/// The zoom a zoom-row action asks for at `zoom`: a step in or out within the preference's limits, or the default;
/// `None` for any other action.
pub fn zoom_for(action: Action, zoom: u32) -> Option<u32> {
    match action {
        Action::ZoomIn => Some((zoom + ZOOM_STEP).min(ZOOM_MAX)),
        Action::ZoomOut => Some(zoom.saturating_sub(ZOOM_STEP).max(ZOOM_MIN)),
        Action::ZoomReset => Some(ZOOM_DEFAULT),
        _ => None,
    }
}
