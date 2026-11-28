//! A main loop of its own, for engines with no GUI loop (headless Chrome): jobs posted from any thread arrive on a
//! channel, and timers set on the loop's thread wait in a heap by due time. The loop sleeps on the channel until the
//! next timer is due. A due timer runs before jobs posted earlier, unlike `dispatch_after` on macOS; nothing may rely
//! on either order.
use crate::base::platform::{MainLoop, Poster};
use std::cell::{Cell, RefCell};
use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Job = Box<dyn FnOnce() + Send>;

/// A timer: due at `due`, and among timers due at once, in the order they were set (`seq`).
struct Timer {
    due: Instant,
    seq: u64,
    job: Box<dyn FnOnce()>,
}

impl PartialEq for Timer {
    fn eq(&self, other: &Self) -> bool {
        (self.due, self.seq) == (other.due, other.seq)
    }
}
impl Eq for Timer {}
impl PartialOrd for Timer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Timer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.due, self.seq).cmp(&(other.due, other.seq))
    }
}

/// The loop, run on the thread that made it (the main thread): `post` and `poster` from anywhere, `after` and `run`
/// on that thread.
pub struct ChannelLoop {
    tx: Sender<Job>,
    rx: Receiver<Job>,
    timers: RefCell<BinaryHeap<Reverse<Timer>>>,
    seq: Cell<u64>,
}

impl ChannelLoop {
    pub fn new() -> ChannelLoop {
        let (tx, rx) = mpsc::channel();
        ChannelLoop { tx, rx, timers: RefCell::new(BinaryHeap::new()), seq: Cell::new(0) }
    }

    /// Run the loop until `done` holds after a job or a timer (it is checked before the first one too). `run` is
    /// this with a `done` that never holds; tests stop the loop with their own.
    pub fn run_until(&self, mut done: impl FnMut() -> bool) {
        while !done() {
            if let Some(job) = self.due_timer() {
                job();
                continue;
            }
            let next = self.timers.borrow().peek().map(|t| t.0.due);
            // the loop holds a sender itself, so the channel never closes
            let job = match next {
                Some(due) => match self.rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                    Ok(job) => job,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match self.rx.recv() {
                    Ok(job) => job,
                    Err(_) => return,
                },
            };
            job();
        }
    }

    /// The earliest timer's job when it is due, taken off the heap (so the job may set timers of its own).
    fn due_timer(&self) -> Option<Box<dyn FnOnce()>> {
        let mut timers = self.timers.borrow_mut();
        if timers.peek()?.0.due > Instant::now() {
            return None;
        }
        timers.pop().map(|t| t.0.job)
    }
}

impl Default for ChannelLoop {
    fn default() -> Self {
        ChannelLoop::new()
    }
}

impl MainLoop for ChannelLoop {
    fn post(&self, f: Box<dyn FnOnce() + Send>) {
        let _ = self.tx.send(f);
    }

    fn after(&self, ms: u64, f: Box<dyn FnOnce()>) {
        let seq = self.seq.get();
        self.seq.set(seq + 1);
        let due = Instant::now() + Duration::from_millis(ms);
        self.timers.borrow_mut().push(Reverse(Timer { due, seq, job: f }));
    }

    fn run(&self) {
        self.run_until(|| false);
    }

    fn poster(&self) -> Poster {
        let tx = self.tx.clone();
        Arc::new(move |f| {
            let _ = tx.send(f);
        })
    }
}
