//! The `peek: settings` screen's model: a General section (the "Open a path on screen" key, read-only, and the
//! select-to-open switch) and a Diagrams section (a row per renderer with its box, pinned version, download size and
//! state); keys move, tick and apply. Pure: `cli::settings` draws it, reads the keys and runs what Enter applies.
use crate::services::renderers::{renderer, Kind, State, States};

/// A key the screen knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenKey {
    Up,
    Down,
    /// Space: tick or untick the row under the cursor.
    Toggle,
    /// Enter: apply every change (select to open's switch, renderers to download or remove).
    Apply,
    /// `q` or Escape.
    Close,
}

/// Where the cursor starts: on the General section (`peek: settings`) or the Diagrams section (`peek: diagrams`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    General,
    Diagrams,
}

/// The keys bound to "Open a path on screen" in herdr's `config.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyShown {
    Bound(Vec<String>),
    NoKey,
}

/// The General section as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct General {
    /// Whether this session has a clipboard of the user's to watch.
    pub select_available: bool,
    pub select_on: bool,
    pub key: KeyShown,
    /// peek added the key to `config.toml` (said on the showing after it did).
    pub key_added: bool,
}

/// What Enter asks for: select to open's new switch (`None`: unchanged), renderers to download and to remove.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Apply {
    pub select: Option<bool>,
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

/// A row the cursor stops on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    Select,
    Renderer(usize),
}

pub struct Screen {
    general: General,
    select_ticked: bool,
    rows: Vec<Row>,
    stops: Vec<Stop>,
    cursor: usize,
    closed: bool,
}

/// The keys line under the sections.
pub const KEYS: &str = "Space: tick   Enter: apply   q: close";

/// How wide the key row is, its key aligned to the right, and how wide select to open's text wraps.
const KEY_ROW: usize = 64;
const TEXT: usize = 62;

const SELECT_TEXT: &str = "Opens a path you select in a pane. peek reads the text of each new copy to check it, skips \
                           copies password managers mark, and stores nothing.";
const NOT_AVAILABLE: &str = "Select to open: not available here (no clipboard of yours to watch)";

impl Screen {
    /// The screen with `general` and the renderers as `states` and `errors` (per `Kind::ALL`) have them, the cursor at
    /// `start`.
    pub fn new(general: General, states: States, errors: [Option<String>; 4], start: Start) -> Screen {
        let rows: Vec<Row> = Kind::ALL
            .into_iter()
            .zip(errors)
            .map(|(kind, error)| {
                let state = states.get(kind);
                Row { kind, state, ticked: state != State::Off, error, note: None }
            })
            .collect();
        let mut stops: Vec<Stop> = Vec::new();
        if general.select_available {
            stops.push(Stop::Select);
        }
        stops.extend((0..rows.len()).map(Stop::Renderer));
        let cursor = match start {
            Start::General => 0,
            Start::Diagrams => stops.iter().position(|s| *s == Stop::Renderer(0)).unwrap_or(0),
        };
        let select_ticked = general.select_on;
        Screen { general, select_ticked, rows, stops, cursor, closed: false }
    }

    /// The renderers' states read again (after an apply), ticks following them; the notes stay.
    pub fn refresh(&mut self, states: States, errors: [Option<String>; 4]) {
        for (row, error) in self.rows.iter_mut().zip(errors) {
            row.state = states.get(row.kind);
            row.ticked = row.state != State::Off;
            row.error = error;
        }
    }

    /// Select to open's switch as it now is (after an apply), its box following it.
    pub fn set_select_on(&mut self, on: bool) {
        self.general.select_on = on;
        self.select_ticked = on;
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
            ScreenKey::Down => self.cursor = (self.cursor + 1).min(self.stops.len() - 1),
            ScreenKey::Toggle => match self.stops[self.cursor] {
                Stop::Select => self.select_ticked = !self.select_ticked,
                Stop::Renderer(i) => self.rows[i].ticked = !self.rows[i].ticked,
            },
            ScreenKey::Close => self.closed = true,
            ScreenKey::Apply => {
                let pick = |f: fn(&Row) -> bool| self.rows.iter().filter(|r| f(r)).map(|r| r.kind).collect();
                let select = (self.general.select_available && self.select_ticked != self.general.select_on)
                    .then_some(self.select_ticked);
                return Some(Apply {
                    select,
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

    /// The index in `lines` of the row the cursor is on.
    pub fn cursor_line(&self) -> usize {
        let general = self.general_lines().len();
        match self.stops[self.cursor] {
            // the header, the key row, its two lines and a blank line come first
            Stop::Select => 5,
            // the General section, a blank line and the Diagrams header
            Stop::Renderer(i) => general + 2 + i,
        }
    }

    /// The General section, a blank line, the Diagrams section, a blank line and the keys line.
    pub fn lines(&self) -> Vec<String> {
        let mut out = self.general_lines();
        out.push(String::new());
        out.push("Diagrams".to_string());
        out.extend(self.rows.iter().map(row_line));
        out.push(String::new());
        out.push(KEYS.to_string());
        out
    }

    fn general_lines(&self) -> Vec<String> {
        let key = match &self.general.key {
            KeyShown::Bound(keys) => format!("key: {}", keys.join(", ")),
            KeyShown::NoKey => "key: no key".to_string(),
        };
        let name = "[•] Open a path on screen";
        let gap = KEY_ROW.saturating_sub(name.chars().count() + key.chars().count()).max(2);
        let how = match (&self.general.key, self.general.key_added) {
            (KeyShown::NoKey, _) => "Bind one with [[keys.command]] in herdr's config.toml.",
            (_, true) => "Added to herdr's config.toml; edit [[keys.command]] there to change it.",
            (_, false) => "To change the key, edit [[keys.command]] in herdr's config.toml.",
        };
        let mut out = vec![
            "General".to_string(),
            format!("{name}{}{key}", " ".repeat(gap)),
            "    Lists the paths in the focused pane; pick one to open it.".to_string(),
            format!("    {how}"),
            String::new(),
        ];
        if self.general.select_available {
            let tick = if self.select_ticked { 'x' } else { ' ' };
            out.push(format!("[{tick}] Select to open"));
            out.extend(wrap(SELECT_TEXT, TEXT).into_iter().map(|l| format!("    {l}")));
        } else {
            out.push(NOT_AVAILABLE.to_string());
        }
        out
    }
}

/// `text`'s words in lines of at most `width` characters.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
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
