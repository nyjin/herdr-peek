//! The core layer: the viewer's platform-neutral state and rules, built on `services` and `base`. Nothing here
//! calls a platform API, a global or the clock.
//!
//! `Viewer` holds the sub-states; its methods (`ext`) take what happened (a key, a script's answer, a timer) and
//! return the `Effect`s that answer it, which `driver::execute` runs. Answers come back as `Event`s carrying the
//! `Reply` or `Timer` the effect named, and each kind's staleness is decided here, by the epoch it carries.
pub mod choices;
pub mod document;
pub mod ext;
pub mod history;
pub mod last_row;
pub mod lock;
pub mod pointer;
pub mod row1;
pub mod selection;
pub mod theme_state;
pub mod tiles;

use crate::base::geom::Viewport;
use crate::base::model::{Action, Item, Mode, SelOp};
use std::path::PathBuf;

/// The page's first terminal row: row 1 is the bar, the zoom row or the find row.
pub const FIRST_ROW: u16 = 2;

/// A new page epoch, the one method that moves both: the load's `marker` (a reply about an older load is stale) and
/// the tiles' `generation` (no tile of the old page is reused). A relayout moves only the generation
/// (`Tiles::invalidate`). Returns the new marker.
pub fn begin_page(doc: &mut document::Document, tiles: &mut tiles::Tiles) -> u64 {
    tiles.invalidate();
    doc.begin_load()
}

/// The viewer's state: the sub-states, and no platform handle.
pub struct Viewer {
    /// The pane, the device pixel ratio, the page zoom, the document's height and the row at the view's top.
    pub vp: Viewport,
    /// The shown item, its view and title, and its loads.
    pub doc: document::Document,
    pub tiles: tiles::Tiles,
    /// The one lock over the web view's scroll position (`lock`): a capture, a pointer script, a screenshot or a
    /// relayout holds it; a relayout or a screenshot asked for meanwhile waits in it.
    pub gate: lock::Gate,
    /// Mouse reports on the page told apart as gestures, and the pointer scripts waiting to run.
    pub pointer: pointer::Pointer,
    pub sel: selection::Selection,
    /// The last row: a toast, the status row, or the page.
    pub last: last_row::LastRow,
    /// Row 1: the bar, the zoom row or the find row, the item under the pointer, the items' ranges and the caret.
    pub row1: row1::Row1State,
    /// Colours and code font for pages: asked of the terminal at start and on reload only.
    pub theme: theme_state::ThemeState,
    pub history: history::History,
    pub choices: choices::Choices,
}

impl Viewer {
    /// Nothing shown yet. `base` is the session folder; `double_click_ms` and `dark` are the system's.
    pub fn new(vp: Viewport, base: PathBuf, double_click_ms: f64, dark: bool) -> Viewer {
        Viewer {
            vp,
            doc: document::Document::new(base),
            tiles: tiles::Tiles::default(),
            gate: lock::Gate::default(),
            pointer: pointer::Pointer::new(double_click_ms),
            sel: selection::Selection::default(),
            last: last_row::LastRow::default(),
            row1: row1::Row1State::default(),
            theme: theme_state::ThemeState::new(dark),
            history: history::History::default(),
            choices: choices::Choices::default(),
        }
    }
}

/// What the core asks the platform to do, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Write to the terminal.
    Write(String),
    /// Run a script in the web view; its answer comes back as `Event::Evaluated` with the reply.
    Eval(String, Reply),
    /// After `ms` milliseconds, `Event::Timer` with the timer.
    After(u64, Timer),
    /// Copy this text to the clipboard; the result comes back as `Event::Copied`.
    CopyText(String),
    /// Open a web address, a mail link or a page's browser copy with the platform's opener (`$PEEK_OPEN` first), off
    /// the main thread.
    Open(String),
    /// Say this in a herdr notification.
    Notify(String),
    /// A viewer function not in core yet: the executor hands it back at once, in its place among the effects, as
    /// `Event::Call`.
    Call(Call),
}

/// What comes back to the core.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A script's answer (`None` when it failed), with the reply its `Effect::Eval` named.
    Evaluated(Reply, Option<String>),
    Timer(Timer),
    /// A `CopyText` effect's result, for `chars` characters.
    Copied { chars: usize, result: Result<(), String> },
    /// A `Call` effect, handed back for the viewer to run.
    Call(Call),
}

/// What a script's answer is about, with the epoch it belongs to. A reply whose epoch has moved on is stale, and the
/// core drops it.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// The find script's matches, for the page of load `marker`; `t0` is when the find ran, for the draw it leads to.
    Find { marker: u64, t0: f64 },
    /// The find highlights cleared, on the page of load `marker`.
    FindClear { marker: u64 },
    /// The hit script's answer (the link under a point), under lock hold `hold`, for the page of load `marker`: for
    /// the status row, or to follow when it was a `click`.
    Hit { hold: u64, marker: u64, click: bool },
    /// The selection script's answer to `op`, under lock hold `hold`, for the page of load `marker`.
    Sel { hold: u64, marker: u64, op: SelOp },
    /// An anchor's top, for the page of load `marker`.
    Anchor { marker: u64 },
    /// A no-op script sent to bring out a held answer (behaviour decision 11); its own answer is ignored.
    Nudge,
}

/// A timer the core set, with the epoch it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub enum Timer {
    /// Toast `id`'s time is up: it ends if it is still the one shown.
    Toast { id: u64 },
    /// The find highlights WebKit paints late after a load, on the page of load `marker`: capture the tiles again.
    FindPaint { marker: u64 },
    /// Lock hold `hold`'s script may still be unanswered, `lock::NUDGE_MS` on: while it is, a no-op script goes to
    /// the web view and the next nudge is set (behaviour decision 11).
    Nudge { hold: u64 },
    /// A step that holds the lock has stayed silent for `lock::WATCHDOG_MS` (behaviour decision 11): it fails, unless
    /// the answer came, which the reply's lock hold tells.
    Watchdog(Reply),
}

/// A viewer function not in core yet (`src/mac/viewer.rs`), run in its place among the effects. Each goes when its
/// function moves into core: Task 11 the document's, Task 12 the rest. `PointerDone` and `NextJob` re-enter the core
/// after such a call, as long as `draw` is one.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// `draw(t)`: put the view on screen; `t` is when the key or event that led to it came.
    Draw(f64),
    /// `scroll(rows, t)`.
    Scroll(i64, f64),
    /// `open(item, mode, keep_top)`.
    Open { item: Item, mode: Mode, keep_top: Option<u64> },
    /// A reload's wait for the terminal's colours, then its open (`place` and its open `token`, both taken at the
    /// press; none with nothing shown).
    Reload { place: Option<history::Place>, token: Option<u64> },
    /// `zoom` by a zoom-row action.
    Zoom(Action),
    /// `screenshot()`.
    Screenshot,
    /// What the lock let through on a release: `start_relayout` or `start_shot`.
    Start(lock::Next),
    /// `Viewer::pointer_done`, after the calls a pointer script's answer led to have run.
    PointerDone,
    /// `Viewer::next_job`, after what came before it has run.
    NextJob,
    /// `prefetch` after `ms` milliseconds.
    PrefetchIn(u64),
    /// `quit()`.
    Quit,
}
