//! The viewer's neutral driver: what runs the platform's adapters (through `base::platform`'s traits) for the viewer.
//! It ranks with the entry points and imports no adapter.
pub mod web;

use crate::base::platform::Platform;
use crate::core::{Effect, Event};
use crate::services::herdr;

/// Run `effects` in order through the platform. Answers come back through `post` as events: a script's as
/// `Event::Evaluated` with its reply, a timer's as `Event::Timer`, a copy's as `Event::Copied` (at once). A `Call` is
/// handed to `post` at once, so it runs in its place among the effects; call this outside any borrow of the viewer's
/// state, as `post` may borrow it.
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
            Effect::CopyText(text) => {
                let result = p.clipboard.copy_text(&text);
                post(Event::Copied { chars: text.chars().count(), result });
            }
            Effect::Open(target) => {
                // the opener waits for its command: never on the main thread
                let opener = p.opener.clone();
                std::thread::spawn(move || {
                    let _ = opener.open(&target);
                });
            }
            Effect::Notify(body) => herdr::notify(&body),
            Effect::Call(c) => post(Event::Call(c)),
        }
    }
}
