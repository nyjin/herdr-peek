//! The "Open a path on screen" pick list's model: the paths found on screen, numbered, the newest first; a digit or
//! Enter opens one, `q` or Escape closes. Pure: `cli::pick` draws it and reads the keys.
use crate::base::text::shorten_path;

/// A key the list knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickKey {
    Up,
    Down,
    /// `1` to `9`: open that row.
    Digit(u8),
    /// Open the row under the cursor.
    Enter,
    /// `q` or Escape.
    Close,
}

pub struct Pick {
    labels: Vec<String>,
    cursor: usize,
    closed: bool,
}

/// The keys line under the rows.
pub const KEYS: &str = "\u{2191}\u{2193} move \u{b7} Enter or 1-9 open \u{b7} q close";

impl Pick {
    pub fn new(labels: Vec<String>) -> Pick {
        Pick { labels, cursor: 0, closed: false }
    }

    /// What `key` does: the index of the row to open, if it opens one.
    pub fn key(&mut self, key: PickKey) -> Option<usize> {
        match key {
            PickKey::Up => self.cursor = self.cursor.saturating_sub(1),
            PickKey::Down => self.cursor = (self.cursor + 1).min(self.labels.len().saturating_sub(1)),
            PickKey::Digit(n) => {
                let row = usize::from(n).checked_sub(1)?;
                return (row < self.labels.len().min(9)).then_some(row);
            }
            PickKey::Enter => return (self.cursor < self.labels.len()).then_some(self.cursor),
            PickKey::Close => self.closed = true,
        }
        None
    }

    pub fn closed(&self) -> bool {
        self.closed
    }

    /// The row the cursor is on.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The rows (the first nine numbered for their digit), an empty line and the keys line.
    pub fn lines(&self) -> Vec<String> {
        self.lines_within(usize::MAX)
    }

    /// `lines`, each row's path shortened to `width` columns with its start and its file name kept
    /// (`base::text::shorten_path`): the end of a path, and its `:line`, are what tells the rows apart.
    pub fn lines_within(&self, width: usize) -> Vec<String> {
        let room = width.saturating_sub(3);
        let mut out: Vec<String> = self
            .labels
            .iter()
            .map(|label| shorten_path(label, room))
            .enumerate()
            .map(|(i, label)| if i < 9 { format!("{}  {label}", i + 1) } else { format!("   {label}") })
            .collect();
        out.push(String::new());
        out.push(KEYS.to_string());
        out
    }
}
