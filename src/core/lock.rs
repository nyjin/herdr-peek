//! The one lock over the web view's scroll position: whatever scrolls the view for a result (a capture from its probe
//! to its snapshot, a pointer script for its eval, a screenshot from its line probe to its snapshot, a relayout from
//! its scroll-and-anchor to its restore) holds it, and nothing else that depends on the scroll runs meanwhile.
//! Requests that come while it is held queue; none is dropped (behaviour decision 5).
use crate::base::geom::Viewport;

/// Who holds the lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    Free,
    /// A tile capture, for this tile.
    Capture(u64),
    Pointer,
    Shot,
    /// A relayout, doing what this request asked for.
    Relayout(RelayoutReq),
}

/// A relayout asked for: a new page zoom, a new pane size, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayoutReq {
    pub zoom: Option<u32>,
    pub resize: bool,
}

impl RelayoutReq {
    /// The relayout's zoom takes effect: the viewport's (every conversion's) here, and the web view's through the zoom
    /// returned, which the caller gives it in the same step (behaviour decision 3). `None` when the request asks for
    /// no zoom.
    pub fn apply_zoom(self, vp: &mut Viewport) -> Option<u32> {
        let zoom = self.zoom?;
        vp.zoom = zoom;
        Some(zoom)
    }
}

/// What a release starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Relayout(RelayoutReq),
    Shot,
}

/// How long a script that holds the lock goes unanswered before it is nudged, and again between nudges (behaviour
/// decision 11): WebKit sometimes holds an answer until the next script is sent, so a no-op script brings it out.
pub const NUDGE_MS: u64 = 100;
/// How long a step that holds the lock (a script or a snapshot) may stay silent, nudges and all, before it counts as
/// failed (behaviour decision 11).
pub const WATCHDOG_MS: u64 = 5000;
/// Why a step failed after `WATCHDOG_MS` (a capture's log line, a screenshot's toast).
pub const SILENT: &str = "no answer in 5 s";

/// Not `Clone`: a copy released would free nothing.
#[derive(Debug, PartialEq, Eq)]
pub struct Gate {
    pub lock: Lock,
    /// The number of the latest hold: it moves on each time the lock is taken and with each step its holder waits on
    /// (`step`), and never repeats, so an answer, a nudge or a watchdog about an earlier hold is told apart from the
    /// current step's.
    pub hold: u64,
    /// A relayout waiting for the lock: every request since the last one started, merged.
    pub relayout: Option<RelayoutReq>,
    /// Screenshots waiting for the lock: each request takes its own, in turn.
    pub shots: u32,
}

impl Default for Gate {
    fn default() -> Gate {
        Gate { lock: Lock::Free, hold: 0, relayout: None, shots: 0 }
    }
}

impl Gate {
    /// Ask for a relayout. It merges with one already waiting: a resize stays asked for, and the latest zoom wins.
    pub fn request_relayout(&mut self, req: RelayoutReq) {
        self.relayout = Some(match self.relayout {
            Some(waiting) => RelayoutReq { zoom: req.zoom.or(waiting.zoom), resize: waiting.resize || req.resize },
            None => req,
        });
    }

    /// Ask for a screenshot. Two asked for while the lock is held are two screenshots.
    pub fn request_shot(&mut self) {
        self.shots += 1;
    }

    /// Take the lock for a capture or a pointer script, when it is free and no relayout or screenshot waits (they go
    /// first). A relayout or a screenshot is not taken this way: it is asked for, and `start` or `release` starts it,
    /// once.
    pub fn try_take(&mut self, what: Lock) -> bool {
        let allowed = self.lock == Lock::Free
            && matches!(what, Lock::Capture(_) | Lock::Pointer)
            && self.relayout.is_none()
            && self.shots == 0;
        if allowed {
            self.lock = what;
            self.hold += 1;
        }
        allowed
    }

    /// When the lock is free, start what waits (a request made while nothing held it): a relayout first, then a
    /// screenshot, which then holds the lock. `None` while the lock is held or nothing waits.
    pub fn start(&mut self) -> Option<Next> {
        if self.lock != Lock::Free {
            return None;
        }
        if let Some(req) = self.relayout.take() {
            self.lock = Lock::Relayout(req);
            self.hold += 1;
            return Some(Next::Relayout(req));
        }
        if self.shots > 0 {
            self.shots -= 1;
            self.lock = Lock::Shot;
            self.hold += 1;
            return Some(Next::Shot);
        }
        None
    }

    /// The zoom asked for last: the waiting relayout's, else the running one's; `None` when no relayout asks for one
    /// (the viewport's zoom is then the one). A zoom press steps from it, so presses made while a relayout runs add up.
    pub fn zoom_asked(&self) -> Option<u32> {
        let running = match self.lock {
            Lock::Relayout(req) => req.zoom,
            _ => None,
        };
        self.relayout.and_then(|req| req.zoom).or(running)
    }

    /// The holder moves on to its next step: a capture from its scroll probe to its snapshot, a screenshot from its
    /// line probe to its scroll probe to its snapshot, a relayout from its anchor to each of its width poll's scripts
    /// to its restore. The new hold, so the step before's late answer, nudges and watchdog change nothing. Only the
    /// holder calls this.
    pub fn step(&mut self) -> u64 {
        self.hold += 1;
        self.hold
    }

    /// Whether hold `hold` still has the lock: false once it was released, and so once a newer hold took it.
    pub fn holds(&self, hold: u64) -> bool {
        self.lock != Lock::Free && self.hold == hold
    }

    /// The holder lets go of the lock, and what waits starts (`start`): captures and pointer scripts resume after,
    /// when they next try to take it. Only the holder calls this.
    pub fn release(&mut self) -> Option<Next> {
        self.lock = Lock::Free;
        self.start()
    }
}
