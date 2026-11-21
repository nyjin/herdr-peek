//! The main loop on macOS: the main dispatch queue, run by `NSApplication` (an accessory app: no Dock icon, no menu
//! bar).
use crate::base::platform::{MainLoop, Poster};
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use std::sync::Arc;
use std::time::Duration;

pub struct MacLoop {
    mtm: MainThreadMarker,
}

impl MacLoop {
    /// The application, made before anything asks AppKit for values (`MacSystem`).
    pub fn new(mtm: MainThreadMarker) -> MacLoop {
        NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        MacLoop { mtm }
    }
}

/// A value handed to `dispatch`, which wants `Send`; it is only ever touched on the main thread.
struct MainOnly<T>(T);
unsafe impl<T> Send for MainOnly<T> {}

impl<T> MainOnly<T> {
    /// Taking the whole box (not its field) keeps the closure capturing the `Send` wrapper.
    fn get(self) -> T {
        self.0
    }
}

impl MainLoop for MacLoop {
    fn post(&self, f: Box<dyn FnOnce() + Send>) {
        DispatchQueue::main().exec_async(f);
    }

    fn after(&self, ms: u64, f: Box<dyn FnOnce()>) {
        let f = MainOnly(f);
        let when = DispatchTime::try_from(Duration::from_millis(ms)).unwrap();
        let _ = DispatchQueue::main().after(when, move || (f.get())());
    }

    fn run(&self) {
        NSApplication::sharedApplication(self.mtm).run();
    }

    fn poster(&self) -> Poster {
        Arc::new(|f| DispatchQueue::main().exec_async(f))
    }
}
