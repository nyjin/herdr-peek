//! System values on macOS: the main screen's scale, the appearance, the double-click interval and the local time.
use crate::base::platform::{LocalTime, System, SystemValues};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEvent, NSScreen};

pub struct MacSystem {
    mtm: MainThreadMarker,
}

impl MacSystem {
    pub fn new(mtm: MainThreadMarker) -> MacSystem {
        MacSystem { mtm }
    }
}

impl System for MacSystem {
    fn values(&self) -> SystemValues {
        let dpr = NSScreen::mainScreen(self.mtm).map(|s| s.backingScaleFactor()).unwrap_or(2.0);
        let dark = NSApplication::sharedApplication(self.mtm).effectiveAppearance().name().to_string().contains("Dark");
        SystemValues { dpr, dark, double_click_ms: NSEvent::doubleClickInterval() * 1000.0 }
    }

    fn local_time(&self) -> LocalTime {
        // SAFETY: time(2) with no out pointer, and localtime_r(3) into a zeroed struct it fills.
        let tm = unsafe {
            let now = libc::time(std::ptr::null_mut());
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&now, &mut tm);
            tm
        };
        LocalTime {
            year: tm.tm_year + 1900,
            month: (tm.tm_mon + 1) as u32,
            day: tm.tm_mday as u32,
            hour: tm.tm_hour as u32,
            minute: tm.tm_min as u32,
            second: tm.tm_sec as u32,
        }
    }
}
