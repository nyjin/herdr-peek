//! The page theme: built from the terminal's colour answers and Ghostty's fonts, at start and on reload only.
use crate::core::history::Place;
use crate::services::theme::{self, PageTheme};
use std::sync::Arc;

/// What waits for the colour query: run once the theme is built.
#[derive(Clone, Debug, PartialEq)]
pub enum AfterAsk {
    /// A reload's open of `place`, with the open `token` taken at the press (none with nothing shown): an open or the
    /// list asked for meanwhile makes it stale (decision 8).
    Reload { place: Option<Place>, token: Option<u64> },
}

/// The colour query and what waits for it.
#[derive(Default)]
pub struct Asker {
    pub query: theme::Asker,
    pub waiters: Vec<AfterAsk>,
}

pub struct ThemeState {
    pub theme: Arc<PageTheme>,
    /// macOS's appearance at start: dark or light when the terminal does not answer with its background.
    pub system_dark: bool,
    pub asker: Asker,
}

/// A query done: the waiters to run, and how many colours the terminal answered.
pub struct Built {
    pub waiters: Vec<AfterAsk>,
    pub answered: usize,
}

impl ThemeState {
    /// The built-in theme for the system's appearance until the terminal answers.
    pub fn new(system_dark: bool) -> ThemeState {
        ThemeState { theme: Arc::new(PageTheme::builtin(system_dark)), system_dark, asker: Asker::default() }
    }

    /// Ask the terminal again, with `then` (if any) to run once the theme is built: the new query's id, or `None`
    /// while one is in flight, which takes `then` along.
    pub fn ask(&mut self, then: Option<AfterAsk>) -> Option<u64> {
        self.asker.waiters.extend(then);
        self.asker.query.start()
    }

    /// Fonts read for query `id`; read after that query finished without them, they go into the theme it built.
    pub fn fonts(&mut self, id: u64, fonts: Vec<String>) {
        if let Some(late) = self.asker.query.fonts(id, fonts) {
            self.theme = Arc::new(PageTheme { code_fonts: late, ..(*self.theme).clone() });
        }
    }

    /// Build the theme once the query in flight is done, or when `deadline` names it (its time is up): fonts not read
    /// by then stay as they were until they come. `None` while the query goes on.
    pub fn finish(&mut self, deadline: Option<u64>) -> Option<Built> {
        let (colors, fonts) = self.asker.query.finish(deadline)?;
        let fonts = fonts.unwrap_or_else(|| self.theme.code_fonts.clone());
        self.theme = Arc::new(PageTheme::from_terminal(&colors, self.system_dark, fonts));
        Some(Built { waiters: std::mem::take(&mut self.asker.waiters), answered: colors.answered() })
    }
}
