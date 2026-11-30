//! The shown document and its loads.
use crate::base::model::{Item, Mode};
use crate::services::renderers::{Kind, States};
use std::path::PathBuf;

/// What the latest page's diagrams need, from its build (`page::Built`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageDiagrams {
    /// The renderers to run before the height is read.
    pub draws: Vec<Kind>,
    /// The formats the page has: a change of their renderer reopens it.
    pub uses: Vec<Kind>,
    /// The renderers' states it was built with.
    pub states: Option<States>,
    /// The drawings cache keys its build issued.
    pub keys: Vec<String>,
    /// The theme it was built for, dark or light: the keys' and the drawings' theme.
    pub dark: bool,
    /// It tells how to turn a renderer on: the `peek: diagrams` screen is offered once it shows.
    pub offer: bool,
}

/// Where the latest load's drawing is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drawing {
    /// Not begun: the next complete ready answer begins it, when the page has renderers to run.
    Idle,
    /// Begun at this time (ms since the viewer started): the time limit counts from it. With the page's height and
    /// top hint before the drawings, for a page that stays silent past the limit.
    Running { since: f64, doc_h: f64, top_hint: f64 },
    /// Every container drawn or failed, or the time limit passed: the next ready answer shows the page.
    Done,
}

pub struct Document {
    pub item: Option<Item>,
    pub mode: Mode,
    /// What the bar shows at its left: the file's name or a message.
    pub title: String,
    /// The number of the latest page load: a reply about an older load is stale.
    pub marker: u64,
    /// The number of the latest open asked for (or of the choice list shown): an open still waiting for the cell size,
    /// asked for before it, is stale.
    pub asked: u64,
    /// The latest load is on screen (and nothing, such as the choice list, stands over it).
    pub loaded: bool,
    /// The page file the latest load wrote under `base`'s `pages/`.
    pub page_file: Option<PathBuf>,
    /// The row to show once the load is done (reload, back, file changes), instead of the page's top hint.
    pub keep_top: Option<u64>,
    /// When the latest load began (its page file written), in ms since the viewer started: it may take 30 s.
    pub load_t0: f64,
    /// When the latest load finished, in ms since the viewer started.
    pub loaded_at: f64,
    /// `/tmp/peek-<uid>/<project>/<session>`: pages, browser copies and screenshots live under it.
    pub base: PathBuf,
    /// The latest page's diagrams.
    pub diagrams: PageDiagrams,
    /// The latest load's drawing.
    pub drawing: Drawing,
    /// The latest page is shown and asks for the screen's offer: the first draw that places its tiles makes it.
    pub offer_pending: bool,
    /// The screen was offered by this viewer: never again.
    pub offered: bool,
}

impl Document {
    pub fn new(base: PathBuf) -> Document {
        Document {
            item: None,
            mode: Mode::Rendered,
            title: "peek".into(),
            marker: 0,
            asked: 0,
            loaded: false,
            page_file: None,
            keep_top: None,
            load_t0: 0.0,
            loaded_at: 0.0,
            base,
            diagrams: PageDiagrams::default(),
            drawing: Drawing::Idle,
            offer_pending: false,
            offered: false,
        }
    }

    /// A new page load: the marker moves on, and the new one is returned for the load's reply to carry.
    pub fn begin_load(&mut self) -> u64 {
        self.drawing = Drawing::Idle;
        self.offer_pending = false;
        self.marker += 1;
        self.marker
    }

    /// An open is asked for, or the choice list shows: the open token moves on, and the new one is returned for the
    /// open to carry through its waits (decision 8). Unlike the marker it leaves the shown page's replies current.
    pub fn begin_open(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }

    /// The shown item's file name (the last part of its label), or `fallback` without an item or a name.
    pub fn file_name(&self, fallback: &str) -> String {
        self.item
            .as_ref()
            .and_then(|i| std::path::Path::new(&i.label).file_name())
            .map_or_else(|| fallback.to_string(), |n| n.to_string_lossy().into_owned())
    }
}
