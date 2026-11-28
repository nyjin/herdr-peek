//! The local wall-clock time, read the same way on every Unix (libc's `localtime_r`).
use crate::base::platform::LocalTime;

/// Now, in the local time zone.
pub fn local_time() -> LocalTime {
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
