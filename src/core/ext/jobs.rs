//! The pointer scripts (`pointer::Job`): queued, run one at a time, each holding the lock for its eval; a held answer
//! is nudged out, and only a long silence fails the step (decision 11). What an answer means is `hover`'s (a hit),
//! `links`' (a click) and `selection`'s.
use crate::core::lock::{Lock, NUDGE_MS, WATCHDOG_MS};
use crate::core::pointer::Job;
use crate::core::{Call, Effect, Reply, Timer, Viewer};
use crate::services::script;

/// The script a nudge sends: it does nothing, and sending it brings out an answer WebKit holds. It evaluates to a
/// string, as every page script does (the web view reads any other answer as none).
pub const NUDGE_JS: &str = "'0'";

/// A script a lock holder waits on, under lock hold `hold`: its eval, a nudge once it has gone `NUDGE_MS`
/// unanswered (`Viewer::nudge`), and its failure after `WATCHDOG_MS` of silence (decision 11).
pub(super) fn held_eval(js: String, reply: Reply, hold: u64) -> Vec<Effect> {
    vec![
        Effect::Eval(js, reply.clone()),
        Effect::After(NUDGE_MS, Timer::Nudge { hold }),
        Effect::After(WATCHDOG_MS, Timer::Watchdog(reply)),
    ]
}

/// A snapshot a lock holder waits on: no nudge (none was seen held), only its failure after `WATCHDOG_MS`.
pub(super) fn held_snapshot(snapshot: Effect, reply: Reply) -> Vec<Effect> {
    vec![snapshot, Effect::After(WATCHDOG_MS, Timer::Watchdog(reply))]
}

impl Viewer {
    /// Queue a pointer script for the shown page; none while a page loads (the pointer meant the page that went) or
    /// while the choice list stands over it. A newer hover replaces one still waiting, and a drag's newer point one
    /// waiting at the back. Then the first waiting script starts, if the lock lets it.
    pub fn job(&mut self, j: Job) -> Vec<Effect> {
        if self.doc.loaded && !self.choices.standing() {
            self.pointer.push(j);
        }
        self.next_job()
    }

    /// Run the first waiting pointer script (it scrolls the page to its point itself), holding the lock for its eval.
    /// Never while anything else holds it or a relayout or screenshot waits in it (the holder's end calls this again),
    /// nor while a page loads; each answer, once handled, starts the next. A script not answered after `NUDGE_MS`
    /// is nudged (`nudge`); one silent for `WATCHDOG_MS` fails.
    pub fn next_job(&mut self) -> Vec<Effect> {
        if !self.doc.loaded || self.pointer.jobs.is_empty() || !self.gate.try_take(Lock::Pointer) {
            return Vec::new();
        }
        let job = self.pointer.next().expect("a job waits");
        let (hold, marker) = (self.gate.hold, self.doc.marker);
        let (js, reply) = match job {
            Job::Hover { x, y } => (script::hit(x, y), Reply::Hit { hold, marker, click: false }),
            Job::Click { x, y } => (script::hit(x, y), Reply::Hit { hold, marker, click: true }),
            Job::Sel(op) => (script::selection(op), Reply::Sel { hold, marker, op }),
        };
        held_eval(js, reply, hold)
    }

    /// While lock hold `hold`'s script is unanswered, send a no-op script after it (WebKit sometimes holds an answer
    /// until the next script comes), and nudge again `NUDGE_MS` later. Nothing once the hold has let go of the lock.
    pub(super) fn nudge(&mut self, hold: u64) -> Vec<Effect> {
        if !self.gate.holds(hold) {
            return Vec::new();
        }
        vec![Effect::Eval(NUDGE_JS.into(), Reply::Nudge), Effect::After(NUDGE_MS, Timer::Nudge { hold })]
    }

    /// A pointer script under lock hold `hold`, for the page of load `marker`, ended: answered, or failed after
    /// `WATCHDOG_MS`. Nothing happens once that hold has let go of the lock (it failed, or its answer came before):
    /// someone else may hold it now. Else the script is done with the view: the lock goes, and a relayout or
    /// screenshot that waited in it starts, reading the view as it was. Only then, unless another page has loaded
    /// since, `handle` deals with the answer (the status row it shows or hides would change a screenshot's height).
    /// Then what the script held up runs (`pointer_done`), after the effects the answer led to.
    pub(super) fn pointer_ended(
        &mut self,
        hold: u64,
        marker: u64,
        now_ms: f64,
        handle: impl FnOnce(&mut Viewer, f64) -> Vec<Effect>,
    ) -> Vec<Effect> {
        if !self.gate.holds(hold) {
            return Vec::new();
        }
        let mut fx = self.release(now_ms);
        if marker == self.doc.marker {
            fx.extend(handle(self, now_ms));
        }
        fx.push(Effect::Call(Call::PointerDone));
        fx
    }

    /// After a pointer script's answer: a draw whose missing tile waited for the script runs now, else the tiles
    /// around the view are fetched; then the next script.
    pub fn pointer_done(&mut self, now_ms: f64) -> Vec<Effect> {
        let mut fx = match std::mem::take(&mut self.tiles.dirty) {
            true => self.draw(now_ms, now_ms),
            false => vec![Effect::After(40, Timer::Prefetch)],
        };
        fx.extend(self.next_job());
        fx
    }
}
