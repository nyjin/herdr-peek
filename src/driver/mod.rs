//! The viewer's neutral driver: what runs the platform's adapters (through `base::platform`'s traits) for the viewer.
//! It ranks with the entry points and imports no adapter.
use crate::base::ansi;
use crate::base::model;
use crate::base::platform::{Payload, Platform};
use crate::core::{Effect, Event, Reading};
use crate::services::fetch::{self, Endpoints};
use crate::services::{herdr, state, theme};
use std::time::Instant;

/// Run `effects` in order through the platform. Answers come back through `post` as events: a script's as
/// `Event::Evaluated` with its reply, a snapshot's as `Event::Snapshotted`, a timer's as `Event::Timer`; a load's
/// start, a copy's result and a measure at once; a fetch's page and the fonts from threads of their own, posted to the
/// main loop. A `Call` is handed to `post` at once, so it runs in its place among the effects; call this outside any
/// borrow of the viewer's state, as `post` may borrow it.
pub fn execute(p: &Platform, effects: Vec<Effect>, post: impl Fn(Event) + Clone + Send + 'static) {
    for effect in effects {
        match effect {
            Effect::Write(s) => p.tty.write(&s),
            Effect::Load { url, marker } => post(Event::LoadStarted { marker, result: p.web.load(&url) }),
            Effect::Eval(js, reply) => {
                let post = post.clone();
                p.web.eval(&js, Box::new(move |answer| post(Event::Evaluated(reply, answer))));
            }
            Effect::Snapshot { rect, out, bg, sink, reply } => {
                let post = post.clone();
                p.web.snapshot(rect, out, bg, sink, Box::new(move |result| post(Event::Snapshotted(reply, result))));
            }
            Effect::Transmit(id, Payload::Shm { name, w, h }) => p.tty.write(&ansi::transmit_shm(id, &name, w, h)),
            Effect::Transmit(id, Payload::Rgba { w, h, bytes }) => {
                p.tty.write(&ansi::transmit_direct(id, w, h, &bytes))
            }
            // a PNG is a file, not a tile: the core never sends one
            Effect::Transmit(_, Payload::Png(_)) => {}
            Effect::Discard(payload) => p.images.discard(&payload),
            Effect::SetFrame(w, h) => p.web.set_frame(w, h),
            Effect::SetZoom(pct) => p.web.set_zoom(pct),
            Effect::SaveZoom(pct) => {
                let _ = state::set_zoom(pct);
            }
            Effect::After(ms, timer) => {
                let post = post.clone();
                p.main.after(ms, Box::new(move || post(Event::Timer(timer))));
            }
            Effect::CopyText(text) => {
                let result = p.clipboard.copy_text(&text);
                post(Event::Copied { chars: text.chars().count(), result });
            }
            Effect::CopyPng(path) => {
                let result = p.clipboard.copy_png(&path);
                post(Event::PngCopied { path, result });
            }
            Effect::Open(target) => {
                // the opener waits for its command: never on the main thread
                let opener = p.opener.clone();
                std::thread::spawn(move || {
                    let _ = opener.open(&target);
                });
            }
            Effect::Notify(body) => herdr::notify(&body),
            Effect::Fetch { url, fresh, token } => fetch_link(p, url, fresh, token, post.clone()),
            Effect::ReadFonts(id) => read_fonts(p, id, post.clone()),
            Effect::Measure(m) => {
                let reading =
                    Reading { size: p.tty.size(), pixels_known: p.tty.pixel_size_known(), time: p.system.local_time() };
                post(Event::Measured(m, reading))
            }
            Effect::Call(c) => post(Event::Call(c)),
        }
    }
}

/// Fetch a GitHub link's page off the main thread (an error page when it fails), then post it as `Event::Fetched`.
/// The cache makes its own folder, private, when it stores a page.
fn fetch_link(p: &Platform, url: String, fresh: bool, token: u64, post: impl Fn(Event) + Send + 'static) {
    let (cache, tokens, poster) = (fetch::cache::links_dir(), p.tokens.clone(), p.main.poster());
    std::thread::spawn(move || {
        let t = model::classify(&url);
        let fetched = match fetch::fetch(&t, &*tokens, &cache, fresh, &Endpoints::default()) {
            Ok(f) => f,
            Err(e) => fetch::error_page(&e, &t),
        };
        poster(Box::new(move || post(Event::Fetched { token, url, fetched })));
    });
}

/// Read Ghostty's code fonts off the main thread, then post them as `Event::FontsRead`.
fn read_fonts(p: &Platform, id: u64, post: impl Fn(Event) + Send + 'static) {
    let poster = p.main.poster();
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let fonts = theme::read_code_fonts();
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        poster(Box::new(move || post(Event::FontsRead { id, fonts, ms })));
    });
}
