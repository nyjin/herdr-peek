//! Links: following one (a local file opens here with history, a web address or a mail link goes to the opener, an
//! anchor scrolls), the history's Back in the bar, and the shown document opened in the browser.
use crate::base::model::{Item, Mode};
use crate::base::text;
use crate::core::history::Place;
use crate::core::{Call, Effect, Reply, Viewer};
use crate::services::page::{self, Doc};
use crate::services::script;
use std::path::PathBuf;

impl Viewer {
    /// Follow `href`: an `#anchor` scrolls to it; a web address or a `mailto:` link goes to the opener (decision 4);
    /// a `file://` link to the shown document or a folder with an anchor scrolls to it, and one to another file opens
    /// it here, pushing the place left onto the history.
    pub(super) fn follow(&mut self, href: &str) -> Vec<Effect> {
        if let Some(frag) = href.strip_prefix('#') {
            return self.scroll_to_anchor(frag);
        }
        if text::is_web_address(href) || href.starts_with("mailto:") {
            return vec![Effect::Open(href.to_string())];
        }
        let Some(rest) = href.strip_prefix("file://") else { return Vec::new() };
        let (path, fragment) = match rest.split_once('#') {
            Some((p, f)) => (text::percent_decode(p), Some(f.to_string())),
            None => (text::percent_decode(rest), None),
        };
        let path = PathBuf::from(path);
        let shown = self.doc.item.as_ref().and_then(|i| i.path.clone());
        let in_folder = shown.as_deref().and_then(|p| p.parent()) == Some(path.as_path());
        let same_doc = in_folder || shown.as_ref() == Some(&path);
        if let (Some(frag), true) = (fragment.as_ref(), same_doc || path.is_dir()) {
            return self.scroll_to_anchor(frag);
        }
        if !path.is_file() {
            return Vec::new();
        }
        let mut fx = Vec::new();
        if let Some(place) = Place::current(&self.doc, &self.vp) {
            self.history.push(place);
            fx.extend(self.history_changed());
        }
        let item = Item { label: path.display().to_string(), path: Some(path), url: None, line: None };
        fx.push(Effect::Call(Call::Open { item, mode: Mode::Rendered, keep_top: None }));
        fx
    }

    /// Scroll to the element with id `frag` in the shown page (`anchored` has its top).
    fn scroll_to_anchor(&mut self, frag: &str) -> Vec<Effect> {
        let js = script::element_top(&text::percent_decode(frag));
        vec![Effect::Eval(js, Reply::Anchor { marker: self.doc.marker })]
    }

    /// An anchor's top in the page of load `marker` (dropped when another page has loaded since): the view moves to
    /// its row ("bring into view"); no element, no move.
    pub(super) fn anchored(&mut self, marker: u64, answer: Option<String>, now_ms: f64) -> Vec<Effect> {
        if marker != self.doc.marker {
            return Vec::new();
        }
        match script::decode::<f64>(answer).filter(|y| *y >= 0.0) {
            Some(y) => {
                self.vp.view_top = self.vp.row_at(y);
                vec![Effect::Call(Call::Draw(now_ms))]
            }
            None => Vec::new(),
        }
    }

    /// The bar's Back item came or went: the items moved, so the one under the pointer is no longer known.
    pub(super) fn history_changed(&mut self) -> Vec<Effect> {
        self.row1.set_hover(None);
        self.draw_bar()
    }

    /// Open the shown item in the browser: a local document as its page with absolute references under `browser/`,
    /// a link at its original address. A copy that cannot be written says why in a herdr notification.
    pub fn browser(&mut self) -> Vec<Effect> {
        let Some(item) = self.doc.item.clone() else { return Vec::new() };
        let target = match (&item.path, &item.url) {
            (Some(path), _) => {
                let opts = self.page_options(item.line);
                let file = self.doc.base.join("browser").join(format!("{}.html", self.doc.file_name("page")));
                match page::browser_page(&Doc::File(path.clone()), &opts).and_then(|h| std::fs::write(&file, h)) {
                    Ok(()) => file.display().to_string(),
                    Err(e) => return vec![Effect::Notify(format!("Cannot open in the browser: {e}"))],
                }
            }
            (None, Some(url)) => url.clone(),
            _ => return Vec::new(),
        };
        vec![Effect::Open(target)]
    }
}
