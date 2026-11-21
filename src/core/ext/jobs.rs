//! The pointer scripts (`pointer::Job`): one at a time, each holding the lock for its eval, with a watchdog
//! (decision 11). What an answer means (a hover, a click, a selection) is still the viewer's (`Call::Pointer`).
use crate::core::lock::{Lock, WATCHDOG_MS};
use crate::core::pointer::Job;
use crate::core::{Call, Effect, Reply, Timer, Viewer};
use crate::services::script;

impl Viewer {
    /// Run the first waiting pointer script (it scrolls the page to its point itself), holding the lock for its eval.
    /// Never while anything else holds it or a relayout or screenshot waits in it (the holder's end calls this again),
    /// nor while a page loads; each answer, once handled, starts the next. A script that has not answered after
    /// `WATCHDOG_MS` counts as failed: it lets go of the lock, and its answer, if it comes later, is dropped.
    pub fn next_job(&mut self) -> Vec<Effect> {
        if !self.doc.loaded || self.pointer.jobs.is_empty() || !self.gate.try_take(Lock::Pointer) {
            return Vec::new();
        }
        let job = self.pointer.next().expect("a job waits");
        let js = match job {
            Job::Hover { x, y } | Job::Click { x, y } => script::hit(x, y),
            Job::Sel(op) => script::selection(op),
        };
        let reply = Reply::Pointer { hold: self.gate.hold, marker: self.doc.marker, job };
        vec![Effect::Eval(js, reply.clone()), Effect::After(WATCHDOG_MS, Timer::Watchdog(reply))]
    }

    /// A pointer script's answer (`None` when it failed or its watchdog fired first) under lock hold `hold`, for the
    /// page of load `marker`. Nothing happens once that hold has let go of the lock (the watchdog fired, or the
    /// answer came before it): someone else may hold it now. Else the script is done with the view: the lock goes,
    /// and a relayout or screenshot that waited in it starts. The answer is handled unless another page has loaded
    /// since; then what the script held up runs (`pointer_done`).
    pub(super) fn pointer_answered(&mut self, hold: u64, marker: u64, job: Job, answer: Option<String>) -> Vec<Effect> {
        if !self.gate.holds(hold) {
            return Vec::new();
        }
        let mut fx = Vec::new();
        if let Some(next) = self.gate.release() {
            fx.push(Effect::Call(Call::Start(next)));
        }
        if marker == self.doc.marker {
            fx.push(Effect::Call(Call::Pointer(job, answer)));
        }
        fx.push(Effect::Call(Call::PointerDone));
        fx
    }

    /// After a pointer script's answer: a draw whose missing tile waited for the script runs now, else the tiles
    /// around the view are fetched; then the next script.
    pub fn pointer_done(&mut self, now_ms: f64) -> Vec<Effect> {
        let first = if std::mem::take(&mut self.tiles.dirty) { Call::Draw(now_ms) } else { Call::PrefetchIn(40) };
        vec![Effect::Call(first), Effect::Call(Call::NextJob)]
    }
}
