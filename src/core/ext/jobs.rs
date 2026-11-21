//! The pointer scripts (`pointer::Job`): one at a time, each holding the lock for its eval; a held answer is nudged
//! out, and only a long silence fails the step (decision 11). What an answer means (a hover, a click, a selection)
//! is still the viewer's (`Call::Pointer`).
use crate::core::lock::{Lock, NUDGE_MS, WATCHDOG_MS};
use crate::core::pointer::Job;
use crate::core::{Call, Effect, Reply, Timer, Viewer};
use crate::services::script;

/// The script a nudge sends: it does nothing, and sending it brings out an answer WebKit holds. It evaluates to a
/// string, as every page script must: the web view reads each answer as one (`0`, a number, ends the viewer).
pub const NUDGE_JS: &str = "'0'";

impl Viewer {
    /// Run the first waiting pointer script (it scrolls the page to its point itself), holding the lock for its eval.
    /// Never while anything else holds it or a relayout or screenshot waits in it (the holder's end calls this again),
    /// nor while a page loads; each answer, once handled, starts the next. A script not answered after `NUDGE_MS`
    /// is nudged (`nudge`); one silent for `WATCHDOG_MS` fails (`pointer_failed`).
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
        let hold = self.gate.hold;
        vec![
            Effect::Eval(js, reply.clone()),
            Effect::After(NUDGE_MS, Timer::Nudge { hold }),
            Effect::After(WATCHDOG_MS, Timer::Watchdog(reply)),
        ]
    }

    /// While lock hold `hold`'s script is unanswered, send a no-op script after it (WebKit sometimes holds an answer
    /// until the next script comes), and nudge again `NUDGE_MS` later. Nothing once the hold has let go of the lock.
    pub(super) fn nudge(&mut self, hold: u64) -> Vec<Effect> {
        if !self.gate.holds(hold) {
            return Vec::new();
        }
        vec![Effect::Eval(NUDGE_JS.into(), Reply::Nudge), Effect::After(NUDGE_MS, Timer::Nudge { hold })]
    }

    /// A pointer script's answer (`None` when the script failed in the page) under lock hold `hold`, for the page of
    /// load `marker`.
    pub(super) fn pointer_answered(&mut self, hold: u64, marker: u64, job: Job, answer: Option<String>) -> Vec<Effect> {
        self.pointer_ended(hold, marker, job, Some(answer))
    }

    /// A pointer script silent for `WATCHDOG_MS`, nudges and all: it fails.
    pub(super) fn pointer_failed(&mut self, hold: u64, marker: u64, job: Job) -> Vec<Effect> {
        self.pointer_ended(hold, marker, job, None)
    }

    /// A pointer script ended: with its answer, or failed (`None`). Nothing happens once its hold has let go of the
    /// lock (it failed, or its answer came before): someone else may hold it now. Else the script is done with the
    /// view: the lock goes, and a relayout or screenshot that waited in it starts. Unless another page has loaded
    /// since, the answer is handled; a failed selection step leaves "has a selection" set instead, as the page may
    /// still hold one, so Esc or a click still clears it. Then what the script held up runs (`pointer_done`).
    fn pointer_ended(&mut self, hold: u64, marker: u64, job: Job, answer: Option<Option<String>>) -> Vec<Effect> {
        if !self.gate.holds(hold) {
            return Vec::new();
        }
        let mut fx = Vec::new();
        if let Some(next) = self.gate.release() {
            fx.push(Effect::Call(Call::Start(next)));
        }
        if marker == self.doc.marker {
            match (job, answer) {
                (Job::Sel(_), None) => self.sel.has = true,
                (job, answer) => fx.push(Effect::Call(Call::Pointer(job, answer.flatten()))),
            }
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
