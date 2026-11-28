//! System values where there is no desktop to ask (over SSH, at a console): not dark, a 400 ms double-click, the
//! screens' scales unknown (`[1.0, 2.0]`, `dpr` 1.0), and a 14 pt font assumed so the starting `dpr` comes from the
//! pane's cell height. The terminal's own answers (its background, its font size) still come first.
use crate::base::platform::{System, SystemValues};

pub struct PlainSystem;

impl System for PlainSystem {
    fn values(&self) -> SystemValues {
        // as `linux::system::defaults`, which an adapter here may not import
        let (scales, default_font_pt) = (vec![1.0, 2.0], Some(14.0));
        SystemValues { scales, dpr: 1.0, dark: false, double_click_ms: 400.0, default_font_pt }
    }
}
