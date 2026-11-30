//! `Viewer`'s methods, by concern: here row 1, the last row's toasts and status row, messages in the page area, keys
//! and the bar's commands, and what answers and timers are handed to; `document` the start, opens, loads and file
//! changes; `draw` the tiles, their captures and scrolls; `relayout` resizes and zooms (and the lock's release);
//! `screenshot`; `theme_ask` the colour query; `choices` new states and the choice list; `find` the find row; `jobs`
//! the pointer scripts; `hover` the mouse and the status row; `selection` the selection; `links` following links,
//! Back and the browser. Each returns the effects that answer it, in order.
pub mod choices;
pub mod document;
pub mod draw;
pub mod find;
pub mod hover;
pub mod jobs;
pub mod links;
pub mod relayout;
pub mod screenshot;
pub mod selection;
pub mod theme_ask;

use super::history::Place;
use super::row1::Row1;
use super::theme_state::AfterAsk;
use super::{Effect, Reply, Timer, Viewer, FIRST_ROW};
use crate::base::ansi;
use crate::base::input::Key;
use crate::base::model::{Action, Mode};
use crate::base::platform::Payload;
use crate::core::last_row::Owner;
use crate::core::lock::SILENT;
use crate::services::page::PageOptions;
use crate::services::widgets;

/// Lines a key or a wheel notch scrolls.
pub const NOTCH: i64 = 3;
/// How long a toast stays on the last row.
pub const TOAST_MS: u64 = 5000;

/// A line for the viewer log.
fn log(line: serde_json::Value) -> Effect {
    Effect::Log(line, None)
}

/// A line for the viewer log with `key`: the ms from `t0` to when it is written.
fn log_since(line: serde_json::Value, key: &'static str, t0: f64) -> Effect {
    Effect::Log(line, Some((key, t0)))
}

impl Viewer {
    /// Rows the page shows (`LastRow::view_rows`).
    pub fn view_rows(&self) -> u32 {
        self.last.view_rows(&self.vp.g, self.pointer.gestures.held())
    }

    /// Whether the status row shows: it owns the last row.
    pub fn status_shown(&self) -> bool {
        self.last.owner(self.pointer.gestures.held()) == Owner::Status
    }

    /// How the shown item's page is built: the theme, the font size for the cell size and zoom, the view, and the
    /// source line to mark.
    pub fn page_options(&self, line: Option<u32>) -> PageOptions {
        PageOptions {
            theme: self.theme.theme.clone(),
            font_px: self.vp.font_px(),
            mode: self.doc.mode,
            line,
            renderers: self.renderers.clone(),
        }
    }

    /// Row 1: the find row while finding, the zoom row while `…` is open, else the bar; the cursor stands in the find
    /// field or is hidden.
    pub fn draw_bar(&mut self) -> Vec<Effect> {
        let (source, back) = (self.doc.mode == Mode::Source, !self.history.is_empty());
        let text = self.row1.render(&self.doc.title, source, back, self.vp.zoom, self.vp.g.cols);
        vec![Effect::Write(format!("{text}{}", ansi::caret(self.row1.caret)))]
    }

    /// Clear the page area and say something there (loading, errors, the choice list).
    pub fn message(&mut self, lines: &[String]) -> Vec<Effect> {
        let mut s = format!("{}\x1b[{FIRST_ROW};1H\x1b[J", ansi::delete_all());
        for (n, l) in lines.iter().enumerate() {
            s.push_str(&format!("\x1b[{};3H{l}", FIRST_ROW as usize + 1 + n));
        }
        // `delete_all` took the images with the placements (herdr frees every image left without one, placed or not):
        // the tiles captured and the selection's strips are gone
        self.tiles.forget();
        self.sel.strips.forget();
        vec![Effect::Write(s)]
    }

    /// Show `text` on the last row for `TOAST_MS` (the page draws one row shorter meanwhile); a click on it takes it
    /// away sooner.
    pub fn toast(&mut self, text: String, now_ms: f64) -> Vec<Effect> {
        self.toast_for(text, TOAST_MS, now_ms)
    }

    /// A toast that stands for `ms`.
    pub fn toast_for(&mut self, text: String, ms: u64, now_ms: f64) -> Vec<Effect> {
        let timer = self.toast_up(text, ms);
        let mut fx = self.draw(now_ms, now_ms);
        fx.push(timer);
        fx
    }

    /// Put `text` on the last row for `ms` and return its timer, for a caller whose own draw follows.
    pub(super) fn toast_up(&mut self, text: String, ms: u64) -> Effect {
        let id = self.last.show_toast(text);
        Effect::After(ms, Timer::Toast { id })
    }

    /// End the toast (a click on it) and give its row back to the page.
    pub fn end_toast(&mut self, now_ms: f64) -> Vec<Effect> {
        self.last.toast = None;
        self.row_back_to_page(now_ms)
    }

    /// Clear the last row a toast stood on and draw the page there again.
    fn row_back_to_page(&mut self, now_ms: f64) -> Vec<Effect> {
        let mut fx = vec![Effect::Write(ansi::clear_row(self.vp.g.rows))];
        fx.extend(self.draw(now_ms, now_ms));
        fx
    }

    /// Draw again after the status row came, went or changed (`was_shown`: it showed before); a row the page takes
    /// back is cleared first, as the page may end above it.
    pub fn redraw_status(&mut self, was_shown: bool, now_ms: f64) -> Vec<Effect> {
        let mut fx = Vec::new();
        if was_shown && !self.status_shown() {
            fx.push(Effect::Write(format!("{}{}", ansi::clear_row(self.vp.g.rows), ansi::caret(self.row1.caret))));
        }
        fx.extend(self.draw(now_ms, now_ms));
        fx
    }

    /// A script's answer, handed to the method for its kind, which drops it when its epoch has moved on.
    pub fn replied(&mut self, reply: Reply, answer: Option<String>, now_ms: f64) -> Vec<Effect> {
        match reply {
            Reply::Find { marker, t0 } => self.found(marker, t0, answer, now_ms),
            Reply::FindClear { marker } => self.find_cleared(marker, now_ms),
            Reply::Hit { hold, marker, click } => {
                self.pointer_ended(hold, marker, now_ms, |v, now| v.hit_answered(click, answer, now))
            }
            Reply::Sel { hold, marker, op } => {
                self.pointer_ended(hold, marker, now_ms, |v, now| v.selected(op, answer, now))
            }
            Reply::Anchor { marker } => self.anchored(marker, answer, now_ms),
            Reply::Nudge => Vec::new(),
            Reply::Ready { marker } => self.ready_answered(marker, answer, now_ms),
            Reply::Drawing { marker } => self.drawing_step(marker, answer),
            Reply::Diagrams { marker } => self.diagrams_answered(marker, answer, now_ms),
            Reply::Drawn { marker } => self.drawn_answered(marker, answer),
            Reply::Images { marker, tries, had_pending } => {
                self.images_answered(marker, tries, had_pending, answer, now_ms)
            }
            Reply::TileProbe { hold, generation, tile, top_css, then, t0 } => {
                self.tile_probed(hold, generation, tile, top_css, then, t0, answer)
            }
            Reply::ShotLine { hold, top_css, h_css, doc } => self.shot_line(hold, top_css, h_css, doc, answer),
            Reply::ShotProbe { hold, top_css, h_css, path } => self.shot_probed(hold, top_css, h_css, path, answer),
            Reply::ScrollAnchor(relayout) => self.anchor_read(relayout, answer, now_ms),
            Reply::Width { relayout, inner, since, last_h } => {
                self.width_answered(relayout, inner, since, last_h, answer, now_ms)
            }
            Reply::Restore(relayout) => self.restored(relayout, answer, now_ms),
            // snapshots answer through `snapshotted`
            Reply::Tile { .. } | Reply::Png { .. } => Vec::new(),
        }
    }

    /// A snapshot's pixels, or why it failed, handed to what asked for it.
    pub fn snapshotted(&mut self, reply: Reply, result: Result<Payload, String>, now_ms: f64) -> Vec<Effect> {
        match reply {
            Reply::Tile { hold, generation, tile, then, t0 } => {
                self.tile_snapped(hold, generation, tile, then, t0, result, now_ms)
            }
            Reply::Png { hold, path } => self.png_snapped(hold, path, result, now_ms),
            // only tiles and screenshots are snapshots
            _ => Vec::new(),
        }
    }

    /// A timer, handed to the method for its kind, which does nothing when its epoch has moved on.
    pub fn timer(&mut self, timer: Timer, now_ms: f64) -> Vec<Effect> {
        match timer {
            Timer::Toast { id } if self.last.end_toast_if(id) => self.row_back_to_page(now_ms),
            Timer::Toast { .. } => Vec::new(),
            Timer::FindPaint { marker } => self.find_paint(marker, now_ms),
            Timer::Nudge { hold } => self.nudge(hold),
            // a failed hit shows or follows nothing; a failed selection step keeps "has a selection" (decision 11)
            Timer::Watchdog(Reply::Hit { hold, marker, click }) => {
                self.pointer_ended(hold, marker, now_ms, |v, now| v.hit_answered(click, None, now))
            }
            Timer::Watchdog(Reply::Sel { hold, marker, .. }) => {
                self.pointer_ended(hold, marker, now_ms, |v, _| v.selection_failed())
            }
            // a failed capture step gives the capture up: logged, and its tile asked for again by what it was for
            Timer::Watchdog(Reply::TileProbe { hold, generation, tile, then, t0, .. })
            | Timer::Watchdog(Reply::Tile { hold, generation, tile, then, t0 }) => {
                self.tile_snapped(hold, generation, tile, then, t0, Err(SILENT.into()), now_ms)
            }
            // a failed screenshot step ends the screenshot, which says so
            Timer::Watchdog(Reply::ShotLine { hold, .. } | Reply::ShotProbe { hold, .. } | Reply::Png { hold, .. }) => {
                self.shot_failed(hold, SILENT, now_ms)
            }
            // a failed relayout step goes on as if it had answered nothing (no anchor: the fallback's place), so the
            // new size and zoom still apply
            Timer::Watchdog(Reply::ScrollAnchor(relayout)) => self.anchor_read(relayout, None, now_ms),
            Timer::Watchdog(Reply::Width { relayout, last_h, .. }) => self.width_failed(relayout, last_h, now_ms),
            Timer::Watchdog(Reply::Restore(relayout)) => self.restored(relayout, None, now_ms),
            // only steps that hold the lock set a watchdog
            Timer::Watchdog(_) => Vec::new(),
            Timer::Ready { marker } => self.poll_ready(marker),
            Timer::Diagrams { marker } => self.poll_diagrams(marker),
            Timer::DiagramsLimit { marker } => self.diagrams_limit(marker, now_ms),
            Timer::Images { marker, tries, had_pending } => self.watch_images(marker, tries, had_pending),
            Timer::Open(ask) => vec![Effect::Measure(super::Measure::Open(ask))],
            Timer::Draw(t_key) => self.draw(t_key, now_ms),
            Timer::Prefetch => self.prefetch(now_ms),
            Timer::Width { relayout, inner, since, last_h } => self.poll_width(relayout, inner, since, last_h),
            Timer::AskDeadline { id } => self.finish_asking(Some(id)),
        }
    }

    /// A key's, an item's or a herdr action's action, at `now_ms`; a row's own (close, the find options and steps) is
    /// `row_act`'s.
    pub fn act(&mut self, action: Action, now_ms: f64) -> Vec<Effect> {
        let place = Place::current(&self.doc, &self.vp);
        match action {
            // Reload reads the terminal's colours and Ghostty's font again first, even with nothing shown. Its open is
            // asked for at the press, when there is a page to reload: an open or the list asked for during that wait
            // makes it stale (decision 8). With nothing shown it asks for no open, so the start-up open still waiting
            // stays current.
            Action::Reload => {
                let token = place.is_some().then(|| self.doc.begin_open());
                self.ask_terminal(Some(AfterAsk::Reload { place, token }))
            }
            Action::Toggle => place.map_or_else(Vec::new, |p| {
                let mode = if p.mode == Mode::Rendered { Mode::Source } else { Mode::Rendered };
                self.open(p.item, mode, None)
            }),
            Action::Find => {
                self.row1.open_find();
                self.draw_bar()
            }
            Action::More => {
                self.row1.open_more();
                self.draw_bar()
            }
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => self.zoom(action, now_ms),
            Action::Screenshot => self.screenshot(now_ms),
            Action::Browser => self.browser(),
            Action::Back => match self.history.pop() {
                Some(p) => {
                    let mut fx = self.history_changed();
                    fx.extend(self.open(p.item, p.mode, Some(p.top)));
                    fx
                }
                None => Vec::new(),
            },
            Action::Close | Action::Case | Action::Word | Action::Regex | Action::Prev | Action::Next => Vec::new(),
        }
    }

    /// A row's own item or key: the find row's options, steps and close, the zoom row's close; anything else is
    /// `act`'s.
    fn row_act(&mut self, action: Action, now_ms: f64) -> Vec<Effect> {
        match action {
            Action::Close if self.row1.find().is_some() => self.close_find(),
            Action::Close => self.close_menu(),
            Action::Case | Action::Word | Action::Regex => self.find_option(action, now_ms),
            Action::Prev => self.find_step(-1, now_ms),
            Action::Next => self.find_step(1, now_ms),
            other => self.act(other, now_ms),
        }
    }

    /// Leave the zoom row for the bar.
    fn close_menu(&mut self) -> Vec<Effect> {
        self.row1.close_more();
        self.draw_bar()
    }

    /// A click on item `n` of the row 1 shows now.
    pub fn row_click(&mut self, n: usize, now_ms: f64) -> Vec<Effect> {
        let items = self.row1.items(self.doc.mode == Mode::Source, !self.history.is_empty());
        match items.get(n).map(|i| i.action) {
            Some(action) => self.row_act(action, now_ms),
            None => Vec::new(),
        }
    }

    /// A key, read at `t` and handled at `now_ms`: the find row's first while it is open, then Esc on the zoom row,
    /// then the page's keys, then the bar's and the zoom row's as their items name them, then a choice list's digits.
    /// A scroll's draw counts its `key_to_written` from `t`; what the key starts counts from `now_ms`, as on base.
    pub fn on_key(&mut self, k: Key, t: f64, now_ms: f64) -> Vec<Effect> {
        if let Some(fx) = self.on_find_key(&k, now_ms) {
            return fx;
        }
        if k == Key::Esc && self.row1.row == Row1::More {
            return self.close_menu();
        }
        let page = (self.view_rows() as i64 - 2).max(1);
        match k {
            Key::Char('q') => vec![Effect::Quit],
            Key::Char('j') | Key::Down => self.scroll(NOTCH, t, now_ms),
            Key::Char('k') | Key::Up => self.scroll(-NOTCH, t, now_ms),
            Key::Char(' ') | Key::PageDown => self.scroll(page, t, now_ms),
            Key::Char('b') | Key::PageUp => self.scroll(-page, t, now_ms),
            Key::Char('g') | Key::Home => self.scroll(i64::MIN / 2, t, now_ms),
            Key::Char('G') | Key::End => self.scroll(i64::MAX / 2, t, now_ms),
            Key::Esc => match self.sel.clear_job() {
                Some(clear) => self.job(clear),
                None => Vec::new(),
            },
            // `=` is `+` without shift; Backspace goes back as `h` does
            Key::Char('=') => self.act(Action::ZoomIn, now_ms),
            Key::Backspace => self.act(Action::Back, now_ms),
            k => {
                // the bar's and the zoom row's keys, as their items name them (in either view, Back included)
                let items: Vec<_> = widgets::bar_items(false, true).into_iter().chain(widgets::more_items()).collect();
                if let Some(action) = widgets::key_action(&items, &k) {
                    return self.act(action, now_ms);
                }
                let Key::Char(c @ '1'..='9') = k else { return Vec::new() };
                match self.choices.items.get((c as usize).wrapping_sub('1' as usize)) {
                    Some(item) => self.open(item.clone(), Mode::Rendered, None),
                    None => Vec::new(),
                }
            }
        }
    }
}
