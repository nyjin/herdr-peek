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

use crate::base::geom::{Geometry, Viewport};
use crate::base::model::{Fetched, Item, Mode, SelOp};
use crate::base::platform::{LocalTime, Payload, Sink};
use lock::RelayoutReq;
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

/// What the core asks the platform to do, in order. An effect whose answer comes back at once (`Load`, `CopyText`,
/// `CopyPng`, `Measure`) is answered where it stands among the effects, after the method that returned it has built
/// its whole list: what depends on the answer is in its handler, and nothing after it in the list may (a
/// `Call::PointerDone` after a copy re-enters the core once the copy's toast is drawn).
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Write to the terminal.
    Write(String),
    /// Load the page at this `file://` URL in the web view; whether it took it comes back at once as
    /// `Event::LoadStarted`, and whether the page is ready from its ready poll (`Reply::Ready`).
    Load { url: String, marker: u64 },
    /// Run a script in the web view; its answer comes back as `Event::Evaluated` with the reply.
    Eval(String, Reply),
    /// Snapshot `rect` (view points) into `sink`: for a tile, `out` is its size in px and `bg` fills what the band
    /// does not. The pixels, or why it failed, come back as `Event::Snapshotted` with the reply.
    Snapshot { rect: [f64; 4], out: (u32, u32), bg: [u8; 3], sink: Sink, reply: Reply },
    /// Send the terminal a tile's pixels as image `id`.
    Transmit(u32, Payload),
    /// Free pixels the terminal will never read.
    Discard(Payload),
    /// Size the web view in points: as wide as the pane, a tile tall (it adds the slack).
    SetFrame(f64, f64),
    /// The web view's page zoom, in percent.
    SetZoom(u32),
    /// Keep the page zoom, in percent, for the next viewer.
    SaveZoom(u32),
    /// After `ms` milliseconds, `Event::Timer` with the timer.
    After(u64, Timer),
    /// Copy this text to the clipboard; the result comes back as `Event::Copied`.
    CopyText(String),
    /// Copy the PNG at this path to the clipboard; the result comes back at once as `Event::PngCopied`.
    CopyPng(PathBuf),
    /// Open a web address, a mail link or a page's browser copy with the platform's opener (`$PEEK_OPEN` first), off
    /// the main thread.
    Open(String),
    /// Say this in a herdr notification.
    Notify(String),
    /// Fetch a link's page off the main thread (an error page when the fetch fails), for open `token`; it comes back
    /// as `Event::Fetched`.
    Fetch { url: String, fresh: bool, token: u64 },
    /// Read the terminal's code fonts off the main thread, for colour query `id`; they come back as
    /// `Event::FontsRead`.
    ReadFonts(u64),
    /// Read the pane's size, whether its pixel size is known and the local time; they come back at once as
    /// `Event::Measured` with what the measure is for.
    Measure(Measure),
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
    /// The web view took load `marker`'s page, or why not.
    LoadStarted { marker: u64, result: Result<(), String> },
    /// A snapshot's pixels, or why it failed, with the reply its `Effect::Snapshot` named.
    Snapshotted(Reply, Result<Payload, String>),
    /// A `CopyPng` effect's result for the PNG at `path`.
    PngCopied { path: PathBuf, result: Result<(), String> },
    /// A link's page, fetched for open `token` (an error page when the fetch failed).
    Fetched { token: u64, url: String, fetched: Fetched },
    /// The code fonts read for colour query `id`, in `ms`.
    FontsRead { id: u64, fonts: Vec<String>, ms: f64 },
    /// What a `Measure` effect read.
    Measured(Measure, Reading),
    /// A `Call` effect, handed back for the viewer to run.
    Call(Call),
}

/// What the platform says when measured: the pane's size, whether its pixel size is known yet (herdr reports it a
/// moment after the pane starts), and the local time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub size: Geometry,
    pub pixels_known: bool,
    pub time: LocalTime,
}

/// What a measure is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Measure {
    /// The start: the web view takes the pane's size.
    Start,
    /// An open waiting for the pane's cell size and the colour answer.
    Open(OpenAsk),
    /// The pane changed size while no page is shown.
    Resize,
    /// A relayout that found its page gone (a load, the list) applies only the size and the zoom.
    Unloaded(RelayoutReq),
    /// A resize's relayout, its anchor read: the new size.
    Relayout(Relayout),
    /// A screenshot's file name, from the local time and its source `line` (the rest as `Reply::ShotLine`).
    Shot { hold: u64, top_css: f64, h_css: f64, doc: String, line: Option<String> },
}

/// An open asked for: what to show and in which view, where the view goes once it is loaded (`keep_top`: reload,
/// back, file changes), the open's `token` (`Document::begin_open`), and how many times it has waited.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenAsk {
    pub item: Item,
    pub mode: Mode,
    pub keep_top: Option<u64>,
    pub token: u64,
    pub tries: u32,
}

/// What follows a tile capture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AfterTile {
    /// The draw that asked for it, again; the key or event it answers came at this time.
    Draw(f64),
    /// The idle prefetch, again.
    Prefetch,
}

/// A relayout under way: under lock hold `hold`, doing `req`, for the page of load `marker`, begun at `t0`. `anchor`
/// is the element at the view's top, once read; `fallback` says where the view goes when it is gone.
#[derive(Clone, Debug, PartialEq)]
pub struct Relayout {
    pub hold: u64,
    pub req: RelayoutReq,
    pub fallback: Fallback,
    pub marker: u64,
    pub t0: f64,
    pub anchor: Option<String>,
}

/// Where a relayout puts the view when the anchored element is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// Where it was (a zoom alone).
    Keep,
    /// At the same share of the document (a resize, with or without a zoom): row `top` of the `rows` rows before.
    Scale { top: u64, rows: u64 },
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
    /// The ready poll's answer for load `marker`.
    Ready { marker: u64 },
    /// The late-image watch's answer for load `marker`, at try `tries`; `had_pending` once an image was seen loading.
    Images { marker: u64, tries: u32, had_pending: bool },
    /// A tile capture's scroll probe, under lock hold `hold`: tile `tile` of layout `generation`, whose top is
    /// `top_css`; `then` follows the capture, begun at `t0`.
    TileProbe { hold: u64, generation: u32, tile: u64, top_css: f64, then: AfterTile, t0: f64 },
    /// A tile capture's snapshot, under lock hold `hold`.
    Tile { hold: u64, generation: u32, tile: u64, then: AfterTile, t0: f64 },
    /// A screenshot's line probe, under lock hold `hold`: the view's top and height in CSS px, the document's name.
    ShotLine { hold: u64, top_css: f64, h_css: f64, doc: String },
    /// A screenshot's scroll probe, under lock hold `hold`, for the PNG at `path`.
    ShotProbe { hold: u64, top_css: f64, h_css: f64, path: PathBuf },
    /// A screenshot's snapshot, under lock hold `hold`.
    Png { hold: u64, path: PathBuf },
    /// A relayout's scroll-and-anchor script: the element at the view's top.
    ScrollAnchor(Relayout),
    /// A relayout's width poll: the page's own width and height, until the width is `inner` (or for 5 s from
    /// `since`). `last_h` is the height the last answer gave, else the page's before the poll: what a poll that
    /// stays silent goes on with. Each of its scripts is a step of its own (a new lock hold).
    Width { relayout: Relayout, inner: f64, since: f64, last_h: f64 },
    /// A relayout's restore script: where the anchored element now is.
    Restore(Relayout),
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
    /// Poll load `marker`'s page again.
    Ready { marker: u64 },
    /// Ask about load `marker`'s late images again.
    Images { marker: u64, tries: u32, had_pending: bool },
    /// An open's wait for the cell size: measure again.
    Open(OpenAsk),
    /// A draw was asked for while one ran: draw again, for the key or event at this time. It reads the state it
    /// finds, as a draw does, so it carries no epoch.
    Draw(f64),
    /// Fetch the tiles around the view, as the state then is (no epoch either).
    Prefetch,
    /// Poll a relayout's page width again (`Reply::Width`).
    Width { relayout: Relayout, inner: f64, since: f64, last_h: f64 },
    /// Colour query `id`'s time is up: the theme is built with what came.
    AskDeadline { id: u64 },
}

/// A viewer function not in core yet (`src/mac/viewer.rs`), run in its place among the effects; Task 12 moves the
/// rest out of the viewer.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// `Viewer::pointer_done`, after the effects a pointer script's answer led to have run: a copy's result comes back
    /// at once, and its toast draws before what the script held up runs.
    PointerDone,
    /// `quit()`.
    Quit,
    /// A line for the viewer log. With `(key, t0)` it also gets `key`: the ms from `t0` to when it is written.
    Log(serde_json::Value, Option<(&'static str, f64)>),
    /// Follow this file's changes (`Viewer::file_changed`), or none; the watch before ends.
    Watch(Option<PathBuf>),
}
