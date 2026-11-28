//! The CDP connection over Chrome's `--remote-debugging-pipe`: JSON messages, each ended by a NUL byte, both ways.
//! Calls are written on the main loop's thread; a reader thread splits what Chrome sends into messages and posts each
//! to the main loop, where its reply reaches the call's callback, or its event the event's handlers. When the pipe
//! closes (Chrome exited or crashed), every pending call, and every call made after, is answered with an error once.
//! A page's commands and events go through its session (`Target.attachToTarget` with `flatten`): `call_in` and
//! `on_event_in` carry the `sessionId`; `call` and `on_event` are the browser's own.
use crate::base::platform::Poster;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

/// What a call's callback gets: the reply's `result`, or the `error`'s message.
pub type Done = Box<dyn FnOnce(Result<Value, String>)>;

/// Splits a byte stream into NUL-terminated messages; a message cut across reads waits for its end.
#[derive(Default)]
pub struct Frames {
    partial: Vec<u8>,
}

impl Frames {
    /// The messages `bytes` completes, without their NULs, in order.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for part in bytes.split_inclusive(|&b| b == 0) {
            match part.strip_suffix(&[0]) {
                Some(end) => {
                    self.partial.extend_from_slice(end);
                    out.push(std::mem::take(&mut self.partial));
                }
                None => self.partial.extend_from_slice(part),
            }
        }
        out
    }
}

/// What the reader thread hands the main loop.
enum Incoming {
    Message(Value),
    /// The call `id` could not be written; why.
    Unsent(u64, String),
    /// The pipe closed; why.
    Closed(String),
}

/// A connection's state, on the main loop's thread only.
#[derive(Default)]
struct State {
    pending: HashMap<u64, Done>,
    /// The handlers by session (`None`: the browser's) and event name.
    events: HashMap<(Option<String>, String), Vec<Rc<dyn Fn(Value)>>>,
    /// Why the pipe closed, once it has.
    closed: Option<String>,
}

thread_local! {
    /// The connections made on this thread, by number: what a post from a reader thread (which must be `Send`, and
    /// so cannot hold the state) finds its connection's state by.
    static CONNECTIONS: RefCell<HashMap<u64, Weak<RefCell<State>>>> = RefCell::new(HashMap::new());
}

static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);

/// A CDP connection. Made, called and dropped on the main loop's thread: `poster` posts to that loop.
pub struct Connection {
    number: u64,
    to_chrome: RefCell<File>,
    next_id: Cell<u64>,
    state: Rc<RefCell<State>>,
    poster: Poster,
}

impl Connection {
    /// A connection writing to `to_chrome` (Chrome's fd 3) and reading `from_chrome` (its fd 4) on a thread of its
    /// own.
    pub fn new(to_chrome: File, from_chrome: File, poster: Poster) -> Connection {
        let number = NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed);
        let state = Rc::new(RefCell::new(State::default()));
        CONNECTIONS.with(|c| c.borrow_mut().insert(number, Rc::downgrade(&state)));
        let reader_poster = poster.clone();
        std::thread::Builder::new()
            .name("cdp-reader".into())
            .spawn(move || read(from_chrome, number, reader_poster))
            .expect("a thread for the CDP reader");
        Connection { number, to_chrome: RefCell::new(to_chrome), next_id: Cell::new(1), state, poster }
    }

    /// Call the browser's `method` with `params`; `done` gets the result on the main loop, never before this returns.
    pub fn call(&self, method: &str, params: Value, done: Done) {
        self.call_in(None, method, params, done)
    }

    /// `call` in the session `session` (a page's, from `Target.attachToTarget`), or the browser's for `None`.
    pub fn call_in(&self, session: Option<&str>, method: &str, params: Value, done: Done) {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let closed = {
            let mut state = self.state.borrow_mut();
            state.pending.insert(id, done);
            state.closed.clone()
        };
        let number = self.number;
        if let Some(why) = closed {
            (self.poster)(Box::new(move || deliver(number, Incoming::Unsent(id, why))));
            return;
        }
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        let mut frame = serde_json::to_vec(&message).unwrap_or_default();
        frame.push(0);
        if let Err(e) = self.to_chrome.borrow_mut().write_all(&frame) {
            let why = format!("writing to Chrome: {e}");
            (self.poster)(Box::new(move || deliver(number, Incoming::Unsent(id, why))));
        }
    }

    /// Run `f` with the `params` of every `method` event of the browser, on the main loop.
    pub fn on_event(&self, method: &str, f: Box<dyn Fn(Value)>) {
        self.on_event_in(None, method, f)
    }

    /// `on_event` for the events of session `session`, or the browser's for `None`.
    pub fn on_event_in(&self, session: Option<&str>, method: &str, f: Box<dyn Fn(Value)>) {
        let key = (session.map(String::from), method.to_string());
        self.state.borrow_mut().events.entry(key).or_default().push(Rc::from(f));
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = CONNECTIONS.try_with(|c| c.borrow_mut().remove(&self.number));
    }
}

/// The reader thread: each message Chrome sends, posted to the main loop, then the close.
fn read(mut from_chrome: File, number: u64, poster: Poster) {
    let mut frames = Frames::default();
    let mut buf = vec![0u8; 64 * 1024];
    let why = loop {
        let n = match from_chrome.read(&mut buf) {
            Ok(0) => break "Chrome closed its pipe".to_string(),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => break format!("reading from Chrome: {e}"),
        };
        for frame in frames.push(&buf[..n]) {
            // a message that does not parse answers nothing: its call is answered when the pipe closes
            if let Ok(message) = serde_json::from_slice::<Value>(&frame) {
                poster(Box::new(move || deliver(number, Incoming::Message(message))));
            }
        }
    };
    poster(Box::new(move || deliver(number, Incoming::Closed(why))));
}

/// On the main loop: what the reader or a failed write handed over, to connection `number`'s callbacks. A
/// connection dropped meanwhile gets nothing. Callbacks and handlers run with the state released, so they may call
/// again.
fn deliver(number: u64, incoming: Incoming) {
    let Some(state) = CONNECTIONS.with(|c| c.borrow().get(&number).and_then(Weak::upgrade)) else { return };
    match incoming {
        Incoming::Message(message) => {
            if let Some(id) = message.get("id").and_then(Value::as_u64) {
                let done = state.borrow_mut().pending.remove(&id);
                if let Some(done) = done {
                    done(reply(&message));
                }
            } else if let Some(method) = message.get("method").and_then(Value::as_str) {
                let session = message.get("sessionId").and_then(Value::as_str).map(String::from);
                let key = (session, method.to_string());
                let handlers = state.borrow().events.get(&key).cloned().unwrap_or_default();
                let params = message.get("params").cloned().unwrap_or(Value::Null);
                for handler in handlers {
                    handler(params.clone());
                }
            }
        }
        Incoming::Unsent(id, why) => {
            let done = state.borrow_mut().pending.remove(&id);
            if let Some(done) = done {
                done(Err(why));
            }
        }
        Incoming::Closed(why) => {
            let pending: Vec<Done> = {
                let mut state = state.borrow_mut();
                state.closed = Some(why.clone());
                let mut ids: Vec<u64> = state.pending.keys().copied().collect();
                ids.sort_unstable();
                ids.into_iter().filter_map(|id| state.pending.remove(&id)).collect()
            };
            for done in pending {
                done(Err(why.clone()));
            }
        }
    }
}

/// A reply's `result`, or its `error`'s message.
fn reply(message: &Value) -> Result<Value, String> {
    match message.get("error") {
        Some(error) => {
            Err(error.get("message").and_then(Value::as_str).map_or_else(|| error.to_string(), String::from))
        }
        None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
    }
}
