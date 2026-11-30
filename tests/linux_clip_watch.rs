//! The Linux select-to-open watcher's shared part (`linux::clip_watch`), against a fake owner: the change id comes
//! from the events alone, a marked copy is skipped by its type names, and the text is asked at most once a change.
//! Pure: it runs on every OS the module compiles on.
use peek::base::copy_mark;
use peek::base::platform::ClipboardWatcher;
use peek::cli::watch::{selected_text, Poll};
use peek::linux::clip_watch::{Changes, EventClipboard, Source, MARKER};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// The current copy's owner as the fake gives it, and how often each was asked.
#[derive(Default)]
struct Owner {
    types: Mutex<Option<Vec<String>>>,
    text: Mutex<Option<String>>,
    type_asks: AtomicUsize,
    text_asks: AtomicUsize,
}

impl Owner {
    fn offer(&self, types: &[&str], text: Option<&str>) {
        *self.types.lock().unwrap() = Some(types.iter().map(|t| t.to_string()).collect());
        *self.text.lock().unwrap() = text.map(str::to_string);
    }
}

struct Fake(Arc<Owner>);

impl Source for Fake {
    fn types(&self) -> Option<Vec<String>> {
        self.0.type_asks.fetch_add(1, Ordering::SeqCst);
        self.0.types.lock().unwrap().clone()
    }
    fn text(&self) -> Option<String> {
        self.0.text_asks.fetch_add(1, Ordering::SeqCst);
        self.0.text.lock().unwrap().clone()
    }
}

fn watcher() -> (EventClipboard, Changes, Arc<Owner>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let owner = Arc::new(Owner::default());
    let changes = Changes::default();
    let clip = EventClipboard::new(changes.clone(), Box::new(Fake(owner.clone())), dir.path().join("copy-mark"));
    (clip, changes, owner, dir)
}

const TEXT: &str = "text/plain;charset=utf-8";

#[test]
fn the_change_id_asks_the_owner_nothing() {
    let (clip, changes, owner, _dir) = watcher();
    assert_eq!(clip.change_id(), Ok(0));
    owner.offer(&[TEXT], Some("docs/a.md"));
    changes.bump();
    assert_eq!(clip.change_id(), Ok(1));
    assert_eq!(owner.type_asks.load(Ordering::SeqCst) + owner.text_asks.load(Ordering::SeqCst), 0);
}

#[test]
fn a_marked_copy_gives_the_marker() {
    let (clip, changes, owner, _dir) = watcher();
    owner.offer(&[TEXT, MARKER], Some("not-a-real-secret"));
    changes.bump();
    assert_eq!(clip.marker().as_deref(), Some(MARKER));
}

#[test]
fn a_marked_change_is_never_read() {
    let (clip, changes, owner, _dir) = watcher();
    let mut poll = Poll::new(&clip).unwrap();
    owner.offer(&[TEXT, MARKER], Some("not-a-real-secret"));
    changes.bump();
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    assert_eq!(owner.text_asks.load(Ordering::SeqCst), 0);
}

#[test]
fn an_unmarked_change_is_read_once() {
    let (clip, changes, owner, _dir) = watcher();
    let mut poll = Poll::new(&clip).unwrap();
    owner.offer(&[TEXT], Some("docs/a.md"));
    changes.bump();
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("docs/a.md".into())));
    assert_eq!(owner.text_asks.load(Ordering::SeqCst), 1, "peek's own copy is checked on the same read");
    assert_eq!(owner.type_asks.load(Ordering::SeqCst), 1, "and the re-check reuses the change's types");
}

#[test]
fn types_that_could_not_be_asked_give_no_text() {
    // an owner too slow to name its types might be a marked one
    let (clip, changes, owner, _dir) = watcher();
    let mut poll = Poll::new(&clip).unwrap();
    *owner.text.lock().unwrap() = Some("docs/a.md".into());
    changes.bump();
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    assert_eq!(owner.text_asks.load(Ordering::SeqCst), 0);
}

#[test]
fn the_same_copy_offered_again_is_no_change() {
    let (clip, changes, owner, _dir) = watcher();
    let mut poll = Poll::new(&clip).unwrap();
    owner.offer(&[TEXT], Some("docs/a.md"));
    changes.bump();
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("docs/a.md".into())));
    changes.bump(); // a clipboard manager takes the copy over
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
}

#[test]
fn peeks_own_copy_is_recognised_by_its_mark() {
    let (clip, changes, owner, dir) = watcher();
    copy_mark::write(&dir.path().join("copy-mark"), "docs/a.md").unwrap();
    owner.offer(&[TEXT], Some("docs/a.md"));
    changes.bump();
    assert!(clip.is_peek_copy());
}

#[test]
fn a_lost_connection_ends_the_watch() {
    let (clip, changes, _owner, _dir) = watcher();
    changes.end("the X server closed the connection".into());
    assert_eq!(clip.change_id(), Err("the X server closed the connection".to_string()));
}
