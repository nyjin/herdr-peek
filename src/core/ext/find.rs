//! The find row: its keys, the query run in the page, the match brought into view, and the highlights cleared.
use crate::base::input::Key;
use crate::base::model::Action;
use crate::core::{Call, Effect, Reply, Timer, Viewer};
use crate::services::{script, widgets};

/// How long after a load WebKit may paint find highlights late, in ms.
const LATE_PAINT_MS: f64 = 700.0;

impl Viewer {
    /// Keys while the find row is open; `None` when the key is not the find row's. Typing always goes into the
    /// query, as in an editor's find field. The row's items name its keys (Enter and Down step to the next match,
    /// Shift+Enter and Up to the previous one, Esc closes, Alt-c, Alt-w and Alt-r turn the options on and off); page
    /// keys (PageUp, PageDown, Home, End) and anything else fall through to the page.
    pub(super) fn on_find_key(&mut self, k: &Key, now_ms: f64) -> Option<Vec<Effect>> {
        self.row1.find()?;
        let steps = match k {
            Key::Down => Some(Action::Next),
            Key::Up => Some(Action::Prev),
            _ => None,
        };
        Some(match (widgets::key_action(&widgets::find_items(), k).or(steps), k) {
            (Some(action), _) => self.row_act(action, now_ms),
            (None, Key::Backspace) => self.find_edit(
                |text| {
                    text.pop();
                },
                now_ms,
            ),
            (None, Key::Char(c)) => self.find_edit(|text| text.push(*c), now_ms),
            _ => return None,
        })
    }

    /// Turn a find option on or off (`FindQuery::toggle`: whole word and regular expression exclude each other).
    pub(super) fn find_option(&mut self, option: Action, now_ms: f64) -> Vec<Effect> {
        if let Some(f) = self.row1.find_mut() {
            f.q.toggle(option);
        }
        self.find_again(now_ms)
    }

    pub(super) fn find_step(&mut self, by: i64, now_ms: f64) -> Vec<Effect> {
        if let Some(f) = self.row1.find_mut() {
            f.index += by;
        }
        self.find_again(now_ms)
    }

    fn find_edit(&mut self, change: impl FnOnce(&mut String), now_ms: f64) -> Vec<Effect> {
        if let Some(f) = self.row1.find_mut() {
            change(&mut f.q.text);
            f.index = 0;
        }
        self.find_again(now_ms)
    }

    /// The query changed: draw the row, then run it.
    fn find_again(&mut self, now_ms: f64) -> Vec<Effect> {
        let mut fx = self.draw_bar();
        fx.extend(self.run_find(now_ms));
        fx
    }

    /// Run the find query in the page; its answer (`found`) moves to the current match.
    pub fn run_find(&mut self, now_ms: f64) -> Vec<Effect> {
        let Some(f) = self.row1.find() else { return Vec::new() };
        vec![Effect::Eval(script::find(&f.q, f.index), Reply::Find { marker: self.doc.marker, t0: now_ms })]
    }

    /// The find script's answer for the page of load `marker` (dropped when another page has loaded since): the
    /// matches and the current one, the view moved to it, and the tiles captured again, as highlights change the page.
    pub(super) fn found(&mut self, marker: u64, t0: f64, answer: Option<String>, now_ms: f64) -> Vec<Effect> {
        if marker != self.doc.marker {
            return Vec::new();
        }
        let (count, index, y) = script::decode::<script::FindReply>(answer).map_or((0, 0, -1.0), |r| (r.0, r.1, r.2));
        if let Some(f) = self.row1.find_mut() {
            f.count = count;
            f.index = index;
        }
        if y >= 0.0 {
            // the match a third of the way down the screen
            let row = self.vp.row_at(y);
            self.vp.view_top = row.saturating_sub(self.view_rows() as u64 / 3);
        }
        self.tiles.invalidate();
        let mut fx = self.draw_bar();
        fx.push(Effect::Call(Call::Draw(t0)));
        // WebKit paints highlights set in the first moments after a load only later: capture again then
        let since = now_ms - self.doc.loaded_at;
        if since < LATE_PAINT_MS {
            fx.push(Effect::After((LATE_PAINT_MS - since) as u64, Timer::FindPaint { marker: self.doc.marker }));
        }
        fx
    }

    /// The late paint's time: the tiles again, while the page and the find row are still there.
    pub(super) fn find_paint(&mut self, marker: u64, now_ms: f64) -> Vec<Effect> {
        if marker != self.doc.marker || self.row1.find().is_none() {
            return Vec::new();
        }
        self.tiles.invalidate();
        vec![Effect::Call(Call::Draw(now_ms))]
    }

    /// Close the find row (back to the row it was opened from) and clear the page's highlights.
    pub fn close_find(&mut self) -> Vec<Effect> {
        self.row1.close_find();
        let mut fx = self.draw_bar();
        fx.push(Effect::Eval(script::find_clear(), Reply::FindClear { marker: self.doc.marker }));
        fx
    }

    /// The highlights are cleared on the page of load `marker` (nothing to redo when another page has loaded since):
    /// the tiles again, the row, the view.
    pub(super) fn find_cleared(&mut self, marker: u64, now_ms: f64) -> Vec<Effect> {
        if marker != self.doc.marker {
            return Vec::new();
        }
        self.tiles.invalidate();
        let mut fx = self.draw_bar();
        fx.push(Effect::Call(Call::Draw(now_ms)));
        fx
    }
}
