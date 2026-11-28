//! System values on a Linux desktop: dark from GNOME's `color-scheme`, the double-click interval from its mouse
//! settings, else the defaults. The screens' scales are not known (no portable way asks): `[1.0, 2.0]`, `dpr` 1.0,
//! and a 14 pt font assumed, so the starting `dpr` comes from the pane's cell height (`Density::scale_for`). The
//! commands go through an injected runner, so the parsing is tested without GNOME.
use crate::base::platform::{System, SystemValues};
use crate::base::proc::output_within;
use std::process::Command;
use std::time::Duration;

/// The double-click interval when the desktop says none, in milliseconds.
pub const DOUBLE_CLICK_MS: f64 = 400.0;

/// The font size assumed when the terminal tells none.
pub const DEFAULT_FONT_PT: f64 = 14.0;

/// The values a Linux system starts from before it asks anything.
pub fn defaults() -> SystemValues {
    SystemValues {
        scales: vec![1.0, 2.0],
        dpr: 1.0,
        dark: false,
        double_click_ms: DOUBLE_CLICK_MS,
        default_font_pt: Some(DEFAULT_FONT_PT),
    }
}

/// A command line's output, or `None` when it cannot run, fails, or takes over 2 s.
pub fn run_command(args: &[&str]) -> Option<String> {
    let (program, rest) = args.split_first()?;
    let out = output_within(Command::new(program).args(rest), Duration::from_secs(2)).ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub struct DesktopSystem {
    run: Box<dyn Fn(&[&str]) -> Option<String>>,
}

impl DesktopSystem {
    /// The desktop's values, asked through `run` (`run_command` for real).
    pub fn new(run: Box<dyn Fn(&[&str]) -> Option<String>>) -> DesktopSystem {
        DesktopSystem { run }
    }

    fn gsettings(&self, schema: &str, key: &str) -> Option<String> {
        (self.run)(&["gsettings", "get", schema, key]).map(|s| s.trim().to_string())
    }
}

impl System for DesktopSystem {
    fn values(&self) -> SystemValues {
        let scheme = self.gsettings("org.gnome.desktop.interface", "color-scheme");
        // `250`, or with its type: `int32 250`
        let double_click = self
            .gsettings("org.gnome.desktop.peripherals.mouse", "double-click")
            .and_then(|v| v.rsplit(' ').next().and_then(|n| n.parse::<f64>().ok()))
            .filter(|ms| *ms > 0.0);
        SystemValues {
            dark: scheme.as_deref() == Some("'prefer-dark'"),
            double_click_ms: double_click.unwrap_or(DOUBLE_CLICK_MS),
            ..defaults()
        }
    }
}
