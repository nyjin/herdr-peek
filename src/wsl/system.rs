//! System values in WSL, from Windows through the PowerShell host: dark from `AppsUseLightTheme`, the double-click
//! interval from Windows' mouse setting, else the defaults. The screens' scales are not known: `[1.0, 2.0]`, `dpr`
//! 1.0 and a 14 pt font assumed, as on desktop Linux, so the starting `dpr` comes from the pane's cell height.
use super::host::Host;
use crate::base::platform::{System, SystemValues};
use std::sync::{Arc, Mutex};

/// The double-click interval when Windows says none, in milliseconds.
pub const DOUBLE_CLICK_MS: f64 = 500.0;

pub struct WinSystem {
    host: Arc<Mutex<Host>>,
}

impl WinSystem {
    pub fn new(host: Arc<Mutex<Host>>) -> WinSystem {
        WinSystem { host }
    }

    fn ask(&self, verb: &str) -> Option<String> {
        self.host.lock().unwrap_or_else(|e| e.into_inner()).call(verb).ok()
    }
}

impl System for WinSystem {
    fn values(&self) -> SystemValues {
        let dark = self.ask("DARK").is_some_and(|v| v.trim() == "1");
        let double_click = self.ask("DBLCLICK").and_then(|v| v.trim().parse::<f64>().ok()).filter(|ms| *ms > 0.0);
        SystemValues {
            scales: vec![1.0, 2.0],
            dpr: 1.0,
            dark,
            double_click_ms: double_click.unwrap_or(DOUBLE_CLICK_MS),
            default_font_pt: Some(14.0),
        }
    }
}
