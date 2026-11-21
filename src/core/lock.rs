//! The one lock over the web view's scroll position: whatever scrolls the view for a result (a capture from its probe
//! to its snapshot, a pointer script for its eval, a screenshot from its line probe to its snapshot, a relayout from
//! its scroll-and-anchor to its restore) holds it, and nothing else that depends on the scroll runs meanwhile.
//! Requests that come while it is held queue; none is dropped (behaviour decision 5).

/// Who holds the lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    Free,
    /// A tile capture, for this tile.
    Capture(u64),
    Pointer,
    Shot,
    Relayout,
}

/// A relayout asked for: a new page zoom, a new pane size, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayoutReq {
    pub zoom: Option<u32>,
    pub resize: bool,
}

/// What a release starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Relayout(RelayoutReq),
    Shot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gate {
    pub lock: Lock,
    /// A relayout waiting for the lock: every request since the last one started, merged.
    pub relayout: Option<RelayoutReq>,
    /// A screenshot waiting for the lock.
    pub shot: bool,
}

impl Default for Gate {
    fn default() -> Gate {
        Gate { lock: Lock::Free, relayout: None, shot: false }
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

    /// Ask for a screenshot.
    pub fn request_shot(&mut self) {
        self.shot = true;
    }

    /// Take the lock for `what` when it is free and nothing that goes first waits: a waiting relayout goes before a
    /// screenshot, and both go before captures and pointer scripts. Waiting requests are left as they are; `release`
    /// starts them.
    pub fn try_take(&mut self, what: Lock) -> bool {
        let allowed = self.lock == Lock::Free
            && match what {
                Lock::Free => false,
                Lock::Relayout => true,
                Lock::Shot => self.relayout.is_none(),
                Lock::Capture(_) | Lock::Pointer => self.relayout.is_none() && !self.shot,
            };
        if allowed {
            self.lock = what;
        }
        allowed
    }

    /// Let go of the lock and start what waits: a relayout first, then a screenshot, which then hold the lock.
    /// Captures and pointer scripts resume after, when they next try to take it. With the lock already free it starts
    /// what waits (a request made while nothing held it).
    pub fn release(&mut self) -> Option<Next> {
        self.lock = Lock::Free;
        if let Some(req) = self.relayout.take() {
            self.lock = Lock::Relayout;
            return Some(Next::Relayout(req));
        }
        if std::mem::take(&mut self.shot) {
            self.lock = Lock::Shot;
            return Some(Next::Shot);
        }
        None
    }
}
