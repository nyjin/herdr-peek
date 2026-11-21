//! The viewer's neutral driver: what runs the platform's adapters (through `base::platform`'s traits) for the viewer.
//! It ranks with the entry points and imports no adapter.
pub mod web;

use crate::base::platform::Platform;
use crate::core::{Effect, Event};

/// Run `effects` in order through the platform. Answers come back through `post` as events: a script's as
/// `Event::Evaluated` with its reply, a timer's as `Event::Timer`. A `Call` is handed to `post` at once, so it runs in
/// its place among the effects; call this outside any borrow of the viewer's state, as `post` may borrow it.
pub fn execute(p: &Platform, effects: Vec<Effect>, post: impl Fn(Event) + Clone + 'static) {
    for effect in effects {
        match effect {
            Effect::Write(s) => p.tty.write(&s),
            Effect::Eval(js, reply) => {
                let post = post.clone();
                p.web.eval(&js, Box::new(move |answer| post(Event::Evaluated(reply, answer))));
            }
            Effect::After(ms, timer) => {
                let post = post.clone();
                p.main.after(ms, Box::new(move || post(Event::Timer(timer))));
            }
            Effect::Call(c) => post(Event::Call(c)),
        }
    }
}
