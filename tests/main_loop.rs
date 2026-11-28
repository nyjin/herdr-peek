//! The portable main loop (`portable::main_loop::ChannelLoop`): posted jobs in order, timers by due time, posts from
//! other threads. Each test runs the loop with `run_until`, which returns once its condition holds after a job, inside
//! `within_5s`: a loop that never gets there fails the test instead of hanging it.
use peek::base::platform::MainLoop;
use peek::portable::main_loop::ChannelLoop;
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// Runs `body` (which makes its own loop: the loop stays on one thread) on a thread of its own, and returns what it
/// returns; fails when it has not returned within 5 s.
fn within_5s<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(body());
    });
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(value) => value,
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("the loop did not finish within 5 s"),
        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("the test body panicked (its message is above)"),
    }
}

/// A shared list the jobs push to.
fn seen() -> Arc<Mutex<Vec<String>>> {
    Arc::new(Mutex::new(Vec::new()))
}

fn push(seen: &Arc<Mutex<Vec<String>>>, what: &str) -> Box<dyn FnOnce() + Send> {
    let (seen, what) = (seen.clone(), what.to_string());
    Box::new(move || seen.lock().unwrap().push(what))
}

fn count(seen: &Arc<Mutex<Vec<String>>>) -> usize {
    seen.lock().unwrap().len()
}

fn taken(seen: Arc<Mutex<Vec<String>>>) -> Vec<String> {
    seen.lock().unwrap().clone()
}

#[test]
fn posts_run_in_order() {
    let got = within_5s(|| {
        let main = ChannelLoop::new();
        let s = seen();
        for what in ["a", "b", "c"] {
            main.post(push(&s, what));
        }
        // a job may post another: it runs after those already queued, `e` among them
        let (s2, poster) = (s.clone(), main.poster());
        main.post(Box::new(move || poster(push(&s2, "posted by d"))));
        main.post(push(&s, "e"));
        main.run_until(|| count(&s) == 5);
        taken(s)
    });
    assert_eq!(got, ["a", "b", "c", "e", "posted by d"]);
}

#[test]
fn after_runs_timers_by_due_time() {
    let got = within_5s(|| {
        let main = ChannelLoop::new();
        let s = seen();
        main.after(30, push(&s, "30 ms"));
        main.after(10, push(&s, "10 ms"));
        // two due at the same time run in the order they were asked for
        main.after(20, push(&s, "20 ms, first"));
        main.after(20, push(&s, "20 ms, second"));
        main.run_until(|| count(&s) == 4);
        taken(s)
    });
    // by due time, whatever the machine's speed: once several are due, the earliest runs first
    assert_eq!(got, ["10 ms", "20 ms, first", "20 ms, second", "30 ms"]);
}

#[test]
fn a_timer_can_set_a_timer() {
    let got = within_5s(|| {
        // `after` is called on the loop's thread, from inside a timer too
        let main = Rc::new(ChannelLoop::new());
        let s = seen();
        let (inner, s2) = (main.clone(), s.clone());
        main.after(5, Box::new(move || inner.after(5, push(&s2, "second"))));
        main.run_until(|| count(&s) == 1);
        taken(s)
    });
    assert_eq!(got, ["second"]);
}

#[test]
fn poster_from_another_thread_reaches_the_loop() {
    let got = within_5s(|| {
        let main = ChannelLoop::new();
        let s = seen();
        let poster = main.poster();
        let s2 = s.clone();
        let thread = std::thread::spawn(move || {
            for what in ["one", "two"] {
                poster(push(&s2, what));
            }
        });
        main.run_until(|| count(&s) == 2);
        thread.join().unwrap();
        taken(s)
    });
    assert_eq!(got, ["one", "two"]);
}
