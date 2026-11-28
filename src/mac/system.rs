//! System values on macOS: the scale of the screen showing the terminal's window, the appearance, the double-click
//! interval and the local time.
use crate::base::geom;
use crate::base::platform::{LocalTime, System, SystemValues};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEvent, NSScreen, NSWorkspace};
use objc2_core_foundation::CFArray;
use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};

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
        let main = || NSScreen::mainScreen(self.mtm).map(|s| s.backingScaleFactor());
        let dpr = terminal_scale(self.mtm).or_else(main).unwrap_or(2.0);
        let dark = NSApplication::sharedApplication(self.mtm).effectiveAppearance().name().to_string().contains("Dark");
        SystemValues { dpr, scales: screen_scales(self.mtm), dark, double_click_ms: NSEvent::doubleClickInterval() * 1000.0 }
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

/// The backing scales of the connected screens.
fn screen_scales(mtm: MainThreadMarker) -> Vec<f64> {
    NSScreen::screens(mtm).iter().map(|s| s.backingScaleFactor()).collect()
}

/// The backing scale of the screen showing the frontmost application's frontmost window: when peek starts, the
/// terminal whose link or action opened it. For a process with no window `NSScreen::mainScreen` is the menu bar's
/// screen, which need not be the terminal's. None when any part is missing (the caller falls back to the main
/// screen).
pub fn terminal_scale(mtm: MainThreadMarker) -> Option<f64> {
    let bounds = frontmost_window_bounds()?;
    let screens = NSScreen::screens(mtm);
    let primary_h = screens.firstObject()?.frame().size.height;
    let frames: Vec<([f64; 4], f64)> = screens
        .iter()
        .map(|s| {
            let f = s.frame();
            ([f.origin.x, f.origin.y, f.size.width, f.size.height], s.backingScaleFactor())
        })
        .collect();
    geom::scale_at(geom::quartz_to_cocoa(bounds, primary_h), &frames)
}

/// The frontmost application's frontmost window's bounds `[x, y, w, h]` in Quartz's coordinates: its first
/// on-screen window at layer 0 (`CGWindowListCopyWindowInfo` lists them front to back, desktop elements left out).
/// Window bounds and owners need no screen-recording permission.
pub fn frontmost_window_bounds() -> Option<[f64; 4]> {
    let pid = NSWorkspace::sharedWorkspace().frontmostApplication()?.processIdentifier();
    let options = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let list = CGWindowListCopyWindowInfo(options, 0)?;
    // SAFETY: CFArray and NSArray are toll-free bridged, and `list` outlives the borrow; its items are dictionaries,
    // and a window's bounds are a dictionary too.
    let windows = unsafe { &*(&*list as *const CFArray as *const NSArray<AnyObject>) };
    windows.iter().find_map(|w| {
        let w = unsafe { Retained::cast_unchecked::<NSDictionary<NSString, AnyObject>>(w) };
        let number = |d: &NSDictionary<NSString, AnyObject>, key: &str| {
            d.objectForKey(&NSString::from_str(key))?.downcast_ref::<NSNumber>().map(|n| n.doubleValue())
        };
        if number(&w, "kCGWindowOwnerPID")? != pid as f64 || number(&w, "kCGWindowLayer")? != 0.0 {
            return None;
        }
        let b = w.objectForKey(&NSString::from_str("kCGWindowBounds"))?;
        let b = unsafe { Retained::cast_unchecked::<NSDictionary<NSString, AnyObject>>(b) };
        Some([number(&b, "X")?, number(&b, "Y")?, number(&b, "Width")?, number(&b, "Height")?])
    })
}
