//! The CDP connection (`cdp::pipe::Connection`) against a fake Chrome on two OS pipes: NUL-terminated JSON both
//! ways, replies matched to their calls by id, events to their handlers, and a closed pipe answering every call.
mod common;

use common::within_5s;
use peek::base::platform::MainLoop;
use peek::cdp::pipe::{Connection, Frames};
use peek::portable::main_loop::ChannelLoop;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::rc::Rc;

/// The fake Chrome's ends of the two pipes.
struct Fake {
    /// What the connection sent.
    from_peek: File,
    /// What the connection reads.
    to_peek: File,
}

impl Fake {
    /// The next `n` messages the connection sent.
    fn requests(&mut self, n: usize) -> Vec<Value> {
        let mut out = Vec::new();
        let mut message = Vec::new();
        let mut byte = [0u8];
        while out.len() < n {
            self.from_peek.read_exact(&mut byte).unwrap();
            if byte[0] == 0 {
                out.push(serde_json::from_slice(&message).unwrap());
                message.clear();
            } else {
                message.push(byte[0]);
            }
        }
        out
    }

    fn send(&mut self, bytes: &[u8]) {
        self.to_peek.write_all(bytes).unwrap();
    }
}

/// A connection on `main`'s thread, and the fake at the pipes' other ends.
fn connect(main: &ChannelLoop) -> (Connection, Fake) {
    let (from_peek, to_chrome) = std::io::pipe().unwrap();
    let (from_chrome, to_peek) = std::io::pipe().unwrap();
    let file = |fd: OwnedFd| File::from(fd);
    let conn = Connection::new(file(to_chrome.into()), file(from_chrome.into()), main.poster());
    (conn, Fake { from_peek: file(from_peek.into()), to_peek: file(to_peek.into()) })
}

type Answers = Rc<RefCell<Vec<(String, Result<Value, String>)>>>;

/// A callback that records its answer under `name`.
fn answer(answers: &Answers, name: &str) -> Box<dyn FnOnce(Result<Value, String>)> {
    let (answers, name) = (answers.clone(), name.to_string());
    Box::new(move |result| answers.borrow_mut().push((name, result)))
}

#[test]
fn frames_split_on_nul() {
    // two messages in one read, and one message across two reads
    let mut frames = Frames::default();
    assert_eq!(frames.push(b"{\"a\":1}\0{\"b\":2}\0"), vec![b"{\"a\":1}".to_vec(), b"{\"b\":2}".to_vec()]);
    assert!(frames.push(b"{\"c\"").is_empty());
    assert_eq!(frames.push(b":3}\0{\"d\""), vec![b"{\"c\":3}".to_vec()]);
    assert_eq!(frames.push(b":4}\0"), vec![b"{\"d\":4}".to_vec()]);
    // and over the pipe: the requests are NUL-terminated, and two replies in one write reach their callbacks
    let got = within_5s(|| {
        let main = ChannelLoop::new();
        let (conn, mut fake) = connect(&main);
        let answers = Answers::default();
        conn.call("Browser.getVersion", json!({}), answer(&answers, "version"));
        conn.call("Page.enable", json!({"x": 1}), answer(&answers, "enable"));
        let sent = fake.requests(2);
        let (one, two) = (sent[0]["id"].as_u64().unwrap(), sent[1]["id"].as_u64().unwrap());
        assert_eq!(sent[0]["method"], "Browser.getVersion");
        assert_eq!((sent[1]["method"].as_str(), &sent[1]["params"]), (Some("Page.enable"), &json!({"x": 1})));
        let replies = format!(
            "{{\"id\":{one},\"result\":{{\"product\":\"Fake/1\"}}}}\0{{\"id\":{two},\"result\":{{}}}}\0"
        );
        fake.send(replies.as_bytes());
        main.run_until(|| answers.borrow().len() == 2);
        let got = answers.borrow().clone();
        format!("{got:?}")
    });
    assert_eq!(got, r#"[("version", Ok(Object {"product": String("Fake/1")})), ("enable", Ok(Object {}))]"#);
}

#[test]
fn replies_match_their_ids() {
    let got = within_5s(|| {
        let main = ChannelLoop::new();
        let (conn, mut fake) = connect(&main);
        let answers = Answers::default();
        let events = Rc::new(RefCell::new(Vec::new()));
        let seen = events.clone();
        conn.on_event("Page.loadEventFired", Box::new(move |params| seen.borrow_mut().push(params)));
        for name in ["first", "second", "third"] {
            conn.call("Runtime.evaluate", json!({"expression": name}), answer(&answers, name));
        }
        let ids: Vec<u64> = fake.requests(3).iter().map(|r| r["id"].as_u64().unwrap()).collect();
        // out of order, an error among them, and an event between them
        fake.send(format!("{{\"id\":{},\"result\":{{\"value\":3}}}}\0", ids[2]).as_bytes());
        fake.send(b"{\"method\":\"Page.loadEventFired\",\"params\":{\"timestamp\":1.5}}\0");
        fake.send(format!("{{\"id\":{},\"error\":{{\"code\":-32000,\"message\":\"no\"}}}}\0", ids[0]).as_bytes());
        fake.send(format!("{{\"id\":{},\"result\":{{\"value\":2}}}}\0", ids[1]).as_bytes());
        main.run_until(|| answers.borrow().len() == 3);
        let got = (answers.borrow().clone(), events.borrow().clone());
        format!("{got:?}")
    });
    let expected = concat!(
        r#"([("third", Ok(Object {"value": Number(3)})), ("first", Err("no")), "#,
        r#"("second", Ok(Object {"value": Number(2)}))], [Object {"timestamp": Number(1.5)}])"#,
    );
    assert_eq!(got, expected);
}

#[test]
fn closed_pipe_answers_every_pending_call() {
    let got = within_5s(|| {
        let main = ChannelLoop::new();
        let (conn, mut fake) = connect(&main);
        let answers = Answers::default();
        for name in ["a", "b", "c"] {
            conn.call("Runtime.evaluate", json!({}), answer(&answers, name));
        }
        fake.requests(3);
        // Chrome goes: both its ends close
        drop(fake);
        main.run_until(|| answers.borrow().len() == 3);
        // a call after the close is answered too, and nothing is answered twice
        conn.call("Runtime.evaluate", json!({}), answer(&answers, "after"));
        let done = Rc::new(RefCell::new(false));
        let mark = done.clone();
        main.after(100, Box::new(move || *mark.borrow_mut() = true));
        main.run_until(|| *done.borrow());
        let got: Vec<(String, bool)> = answers.borrow().iter().map(|(n, r)| (n.clone(), r.is_err())).collect();
        got
    });
    let names: Vec<&str> = got.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names.len(), 4, "{got:?}");
    assert!(got.iter().all(|(_, err)| *err), "{got:?}");
    for name in ["a", "b", "c", "after"] {
        assert_eq!(names.iter().filter(|n| **n == name).count(), 1, "{got:?}");
    }
}

#[test]
fn session_calls_and_events_carry_the_session() {
    let got = within_5s(|| {
        let main = ChannelLoop::new();
        let (conn, mut fake) = connect(&main);
        let answers = Answers::default();
        let events = Rc::new(RefCell::new(Vec::new()));
        let (page, browser) = (events.clone(), events.clone());
        conn.on_event_in(Some("S1"), "Page.loadEventFired", Box::new(move |_| page.borrow_mut().push("page")));
        conn.on_event("Page.loadEventFired", Box::new(move |_| browser.borrow_mut().push("browser")));
        conn.call_in(Some("S1"), "Runtime.evaluate", json!({}), answer(&answers, "in S1"));
        conn.call("Target.getTargets", json!({}), answer(&answers, "browser"));
        let sent = fake.requests(2);
        assert_eq!(sent[0]["sessionId"], "S1");
        assert!(sent[1].get("sessionId").is_none(), "{sent:?}");
        // an event of the session reaches the session's handlers only, one of another session nobody's
        fake.send(b"{\"method\":\"Page.loadEventFired\",\"params\":{},\"sessionId\":\"S1\"}\0");
        fake.send(b"{\"method\":\"Page.loadEventFired\",\"params\":{},\"sessionId\":\"S2\"}\0");
        fake.send(b"{\"method\":\"Page.loadEventFired\",\"params\":{}}\0");
        let replies = format!("{{\"id\":{},\"result\":{{}},\"sessionId\":\"S1\"}}\0", sent[0]["id"]);
        fake.send(replies.as_bytes());
        fake.send(format!("{{\"id\":{},\"result\":{{}}}}\0", sent[1]["id"]).as_bytes());
        main.run_until(|| answers.borrow().len() == 2);
        let names: Vec<String> = answers.borrow().iter().map(|(n, _)| n.clone()).collect();
        let seen: Vec<&str> = events.borrow().clone();
        (names, seen)
    });
    assert_eq!(got, (vec!["in S1".to_string(), "browser".to_string()], vec!["page", "browser"]));
}
