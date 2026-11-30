//! The `peek: diagrams` screen's model (spec "The settings screen"): a row per renderer with its box, pinned
//! version, download size and state; keys move, tick and apply. Pure: `cli::diagrams` draws it, reads the keys and
//! runs what Enter applies.
use crate::services::renderers::{renderer, Kind, State, States};

/// A key the screen knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenKey {
    Up,
    Down,
    /// Space: tick or untick the row under the cursor.
    Toggle,
    /// Enter: download what was ticked, remove what was unticked.
    Apply,
    /// `q` or Escape.
    Close,
}

/// What Enter asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Apply {
    pub install: Vec<Kind>,
    pub remove: Vec<Kind>,
}

struct Row {
    kind: Kind,
    state: State,
    ticked: bool,
    /// Why the last automatic update failed (`renderers::last_error`).
    error: Option<String>,
    /// What the last apply did to the row, or is doing: a download's progress, a failure.
    note: Option<String>,
}

pub struct Screen {
    rows: Vec<Row>,
    cursor: usize,
    closed: bool,
}

/// The keys line under the rows.
pub const KEYS: &str = "Space: tick   Enter: apply   q: close";

impl Screen {
    /// The rows as `states` and `errors` (per `Kind::ALL`) have them.
    pub fn new(states: States, errors: [Option<String>; 4]) -> Screen {
        let rows = Kind::ALL
            .into_iter()
            .zip(errors)
            .map(|(kind, error)| {
                let state = states.get(kind);
                Row { kind, state, ticked: state != State::Off, error, note: None }
            })
            .collect();
        Screen { rows, cursor: 0, closed: false }
    }

    /// The renderers' states read again (after an apply), ticks following them; the notes stay.
    pub fn refresh(&mut self, states: States, errors: [Option<String>; 4]) {
        for (row, error) in self.rows.iter_mut().zip(errors) {
            row.state = states.get(row.kind);
            row.ticked = row.state != State::Off;
            row.error = error;
        }
    }

    /// Put `note` on `kind`'s row (`None` clears it).
    pub fn note(&mut self, kind: Kind, note: Option<String>) {
        if let Some(row) = self.rows.iter_mut().find(|r| r.kind == kind) {
            row.note = note;
        }
    }

    /// What `key` does; Enter answers what to apply.
    pub fn key(&mut self, key: ScreenKey) -> Option<Apply> {
        match key {
            ScreenKey::Up => self.cursor = self.cursor.saturating_sub(1),
            ScreenKey::Down => self.cursor = (self.cursor + 1).min(self.rows.len() - 1),
            ScreenKey::Toggle => {
                let row = &mut self.rows[self.cursor];
                row.ticked = !row.ticked;
            }
            ScreenKey::Close => self.closed = true,
            ScreenKey::Apply => {
                let pick = |f: fn(&Row) -> bool| self.rows.iter().filter(|r| f(r)).map(|r| r.kind).collect();
                return Some(Apply {
                    install: pick(|r| r.ticked && r.state == State::Off),
                    remove: pick(|r| !r.ticked && r.state != State::Off),
                });
            }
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

    /// The rows, an empty line and the keys line.
    pub fn lines(&self) -> Vec<String> {
        let mut out: Vec<String> = self.rows.iter().map(row_line).collect();
        out.push(String::new());
        out.push(KEYS.to_string());
        out
    }
}

fn row_line(row: &Row) -> String {
    let r = renderer(row.kind);
    let mb = r.bytes() as f64 / (1024.0 * 1024.0);
    let tick = if row.ticked { 'x' } else { ' ' };
    let state = match (row.ticked, row.state) {
        (true, State::Off) => "to download".to_string(),
        (false, State::Ready | State::Pending) => "to remove".to_string(),
        (_, State::Ready) => "installed".to_string(),
        (_, State::Pending) => match &row.error {
            Some(e) => format!("update pending: {e}"),
            None => "update pending".to_string(),
        },
        (_, State::Off) => String::new(),
    };
    let state = match &row.note {
        Some(note) => note.clone(),
        None => state,
    };
    let line = format!("[{tick}] {:<8}{:>9}{:>6.1} MB   {state}", row.kind.label(), r.version, mb);
    line.trim_end().to_string()
}
