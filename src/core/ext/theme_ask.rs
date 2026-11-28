//! The colour query: the terminal is asked for its colours (herdr answers with the outer terminal's) and Ghostty's
//! code fonts are read, then the page theme is built and what waited runs. Only at start and on reload: a theme
//! change while the viewer is open is not followed. When a query is done is `theme::Asker`'s rule, with a 300 ms
//! deadline.
use super::log;
use crate::base::ansi;
use crate::core::history::Place;
use crate::core::theme_state::AfterAsk;
use crate::core::{choices, Effect, Timer, Viewer};
use serde_json::json;

/// How long the terminal has to answer.
const ASK_MS: u64 = 300;

impl Viewer {
    /// Ask the terminal for its colours and read the fonts (`Effect::ReadFonts`), with `then` to run once the theme
    /// is built. A query already in flight takes `then` along.
    pub(super) fn ask_terminal(&mut self, then: Option<AfterAsk>) -> Vec<Effect> {
        let Some(id) = self.theme.ask(then) else { return Vec::new() };
        let deadline = Effect::After(ASK_MS, Timer::AskDeadline { id });
        vec![Effect::Write(ansi::color_query()), Effect::ReadFonts(id), deadline]
    }

    /// An OSC answer: a colour for the query in flight; one with no query in flight (late, or not asked for) changes
    /// nothing.
    pub fn on_osc(&mut self, body: &str) -> Vec<Effect> {
        if self.theme.asker.query.answer(body) {
            self.finish_asking(None)
        } else {
            Vec::new()
        }
    }

    /// The terminal's device attributes: it has answered all it will.
    pub fn on_attributes(&mut self) -> Vec<Effect> {
        self.theme.asker.query.attributes();
        self.finish_asking(None)
    }

    /// The fonts read for query `id`, in `ms`. Read after the deadline, the theme built without them takes them now,
    /// so later pages show them.
    pub fn fonts_read(&mut self, id: u64, fonts: Vec<String>, font_pt: Option<f64>, ms: f64) -> Vec<Effect> {
        let mut fx = vec![log(json!({"ev": "fonts", "id": id, "ms": ms, "fonts": fonts, "font_pt": font_pt}))];
        self.density.font_pt = font_pt.or(self.density.font_pt);
        self.theme.fonts(id, fonts);
        fx.extend(self.finish_asking(None));
        fx
    }

    /// Build the theme once the query in flight is done, or when `deadline` names it (its time is up): fonts not read
    /// by then stay as they were until they come. Then what waited runs.
    pub(super) fn finish_asking(&mut self, deadline: Option<u64>) -> Vec<Effect> {
        let Some(built) = self.theme.finish(deadline) else { return Vec::new() };
        let (dark, fonts) = (self.theme.theme.dark, &self.theme.theme.code_fonts);
        let mut fx = vec![log(json!({"ev": "theme", "answered": built.answered, "dark": dark, "fonts": fonts}))];
        for then in built.waiters {
            fx.extend(self.after_ask(then));
        }
        fx
    }

    /// What waited for the theme.
    fn after_ask(&mut self, then: AfterAsk) -> Vec<Effect> {
        match then {
            // the reload's open, unless an open or the list asked for meanwhile made its token stale (decision 8)
            AfterAsk::Reload { place: Some(place), token: Some(token) } if self.doc.asked == token => match place {
                Place { item, top, .. } if item.path.is_none() && item.url.is_some() => {
                    // fetched again without `open_now`: the list, if it stood, is done as well (decision 9)
                    choices::page_opens(&mut self.choices, &mut self.doc, Some(top));
                    self.fetch_link(item.url.unwrap(), true)
                }
                p => self.open(p.item, p.mode, Some(p.top)),
            },
            AfterAsk::Reload { .. } => Vec::new(),
        }
    }
}
