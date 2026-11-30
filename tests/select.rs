//! Select to open: which clipboard texts count, which pane a selection came from, and what it opens.
//!
//! Korean appears here on purpose: Korean attaches particles to the word before them without a space, so herdr's
//! double-click copies a path together with its particle, and Korean folder and file names must still open as
//! selected. The strings are the sample content those rules are about.
mod common;

use peek::base::platform::ClipboardWatcher;
use peek::cli::watch::{selected_text, Poll};
use peek::services::resolve::Context;
use peek::services::select::{forms, path_shaped, paths_on_screen, resolve, source_pane, usable, Screen, PICK_MAX};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;

/// A git repository the selections are made in.
struct Repo(common::Temp);

impl Repo {
    fn new() -> Self {
        Repo(common::Temp::repo())
    }

    /// Creates the file (and its folders) with `bytes` and returns its real path.
    fn file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        fs::canonicalize(common::write_file(&self.0.root, rel, bytes)).unwrap()
    }

    fn ctx(&self) -> Context {
        common::ctx(&self.0.root, &self.0.root, None)
    }

    fn open(&self, text: &str) -> Option<(Vec<PathBuf>, Option<u32>)> {
        resolve(text, &self.ctx())
    }
}

fn one(found: Option<(Vec<PathBuf>, Option<u32>)>) -> (PathBuf, Option<u32>) {
    let (paths, line) = found.expect("the selection should open something");
    assert_eq!(paths.len(), 1, "{paths:?}");
    (paths[0].clone(), line)
}

#[test]
fn usable_takes_one_trimmed_line() {
    assert_eq!(usable("docs/a.md"), Some("docs/a.md"));
    assert_eq!(usable("  docs/a.md \n"), Some("docs/a.md"));
    assert_eq!(usable(""), None);
    assert_eq!(usable("   "), None);
    assert_eq!(usable("docs/a.md\ndocs/b.md"), None);
    assert_eq!(usable("\u{1b}[31mdocs/a.md"), None);
    assert_eq!(usable(&"a".repeat(1025)), None);
    assert!(usable(&"a".repeat(1024)).is_some());
}

#[test]
fn screen_match_by_row_and_across_wrapped_rows() {
    let screens = [Screen { pane: "w1:p1", focused: false, text: "$ ls\ndocs/a.md\n$\n" }];
    assert_eq!(source_pane("docs/a.md", &screens), Some("w1:p1"));
    assert_eq!(source_pane("docs/b.md", &screens), None);
    // A long line the terminal wrapped: the selection holds it whole.
    let wrapped = [Screen { pane: "w1:p2", focused: false, text: "see docs/super\npowers/a.md now\n" }];
    assert_eq!(source_pane("docs/superpowers/a.md", &wrapped), Some("w1:p2"));
}

#[test]
fn focused_pane_wins_when_several_show_the_text() {
    let screens = [
        Screen { pane: "w1:p1", focused: false, text: "docs/a.md" },
        Screen { pane: "w1:p2", focused: true, text: "docs/a.md" },
    ];
    assert_eq!(source_pane("docs/a.md", &screens), Some("w1:p2"));
    let unfocused = [
        Screen { pane: "w1:p1", focused: false, text: "docs/a.md" },
        Screen { pane: "w1:p2", focused: false, text: "docs/a.md" },
    ];
    assert_eq!(source_pane("docs/a.md", &unfocused), Some("w1:p1"));
}

#[test]
fn forms_drop_up_to_four_characters_from_the_end() {
    assert_eq!(forms("abc.md를"), vec!["abc.md를", "abc.md", "abc.m", "abc.", "abc"]);
    assert_eq!(forms("ab"), vec!["ab", "a"]);
}

#[test]
fn path_shape_needs_a_slash_an_extension_or_a_line() {
    for text in ["bin/peek", "a.md", "kitty.rs:58", "docs/", "./run"] {
        assert!(path_shaped(text), "{text}");
    }
    for text in ["peek", "LICENSE", "README", "peeking", "kitty.rs:58에서"] {
        assert!(!path_shaped(text), "{text}");
    }
}

#[test]
fn opens_as_selected() {
    let repo = Repo::new();
    let a = repo.file("docs/a.md", b"# a\n");
    assert_eq!(one(repo.open("docs/a.md")), (a.clone(), None));
    // A shortened path resolves like a click: the git checkout's files by tail.
    assert_eq!(one(repo.open("a.md")), (a, None));
}

#[test]
fn korean_names_open_as_selected() {
    let repo = Repo::new();
    let minutes = repo.file("회의록/3월.md", b"# minutes\n");
    assert_eq!(one(repo.open("회의록/3월.md")), (minutes, None));
}

#[test]
fn a_particle_after_the_path_is_dropped() {
    let repo = Repo::new();
    let minutes = repo.file("회의록/3월.md", b"# minutes\n");
    let kitty = repo.file("src/kitty.rs", b"fn main() {}\n");
    assert_eq!(one(repo.open("회의록/3월.md를")), (minutes, None));
    assert_eq!(one(repo.open("src/kitty.rs:58에서")), (kitty, Some(58)));
}

#[test]
fn a_name_that_really_ends_in_a_particle_opens_as_selected() {
    let repo = Repo::new();
    repo.file("notes/x.md", b"short\n");
    let real = repo.file("notes/x.md를", b"the file with the particle in its name\n");
    assert_eq!(one(repo.open("notes/x.md를")), (real, None));
}

#[test]
fn folders_open_nothing() {
    let repo = Repo::new();
    repo.file("docs/superpowers/specs/a.md", b"# a\n");
    assert_eq!(repo.open("docs/superpowers/specs/"), None);
    assert_eq!(repo.open("docs/superpowers/specs/에"), None);
}

#[test]
fn words_that_name_a_file_by_its_tail_open_nothing() {
    let repo = Repo::new();
    repo.file("herdr-plugins/peek/bin/peek", b"#!/bin/sh\n");
    repo.file("LICENSE", b"MIT\n");
    for word in ["peek", "peeking", "LICENSE"] {
        assert_eq!(repo.open(word), None, "{word}");
    }
    // With a slash it is a path.
    assert!(repo.open("bin/peek").is_some());
}

#[test]
fn binary_files_are_skipped_but_images_are_not() {
    let repo = Repo::new();
    repo.file("data/blob.bin", b"\x00\x01\x02");
    let png = repo.file("img/a.png", b"\x89PNG\r\n\x1a\n\x00\x00");
    assert_eq!(repo.open("data/blob.bin"), None);
    assert_eq!(one(repo.open("img/a.png")), (png, None));
}

#[test]
fn web_addresses_are_left_to_ctrl_click() {
    let repo = Repo::new();
    repo.file("a.md", b"# a\n");
    assert_eq!(repo.open("https://example.com/a.md"), None);
}

/// macOS file systems find a decomposed (NFD) name by its composed (NFC) spelling; the screen shows NFC. Linux file
/// systems compare bytes, so this holds on macOS only.
#[cfg(target_os = "macos")]
#[test]
fn a_decomposed_korean_name_opens_by_its_composed_spelling() {
    let repo = Repo::new();
    // "한글" written as conjoining jamo (NFD), the way some macOS tools save names.
    let nfd = "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}";
    let path = repo.file(&format!("문서/{nfd}.md"), b"# nfd\n");
    let (found, _) = one(repo.open("문서/한글.md"));
    assert_eq!(fs::canonicalize(found).unwrap(), fs::canonicalize(&path).unwrap());
}

/// A clipboard whose change id, text and marker the test sets; it counts every call the watcher makes.
struct FakeClipboard {
    id: Cell<u64>,
    text: RefCell<Option<String>>,
    marker: RefCell<Option<String>>,
    reads: Cell<usize>,
    /// Calls to `change_id`, `marker` and `is_peek_copy` (text reads are `reads`).
    looks: Cell<usize>,
    peek: Cell<bool>,
    /// Whether the same text can come back as a new change (`ClipboardWatcher::reoffers`).
    reoffers: Cell<bool>,
    /// What lands on the clipboard while the next `text()` runs: a new change, or a marker on the same change.
    on_read: Cell<OnRead>,
    /// Why the clipboard can no longer be seen, once it cannot.
    broken: RefCell<Option<String>>,
}

#[derive(Clone, Copy, PartialEq)]
enum OnRead {
    Nothing,
    NewChange,
    Marker,
}

impl FakeClipboard {
    fn new(id: u64, text: &str) -> Self {
        FakeClipboard {
            id: Cell::new(id),
            text: RefCell::new(Some(text.into())),
            marker: RefCell::new(None),
            reads: Cell::new(0),
            looks: Cell::new(0),
            peek: Cell::new(false),
            reoffers: Cell::new(false),
            on_read: Cell::new(OnRead::Nothing),
            broken: RefCell::new(None),
        }
    }

    fn copy(&self, text: &str) {
        self.id.set(self.id.get() + 1);
        *self.text.borrow_mut() = Some(text.into());
        *self.marker.borrow_mut() = None;
        self.peek.set(false);
    }

    /// A copy its app marked "do not record" with `marker`.
    fn copy_marked(&self, text: &str, marker: &str) {
        self.copy(text);
        *self.marker.borrow_mut() = Some(marker.into());
    }

    /// A copy peek made itself (carrying peek's mark).
    fn copy_from_peek(&self, text: &str) {
        self.copy(text);
        self.peek.set(true);
    }

    /// Every call the watcher made, text reads included.
    fn calls(&self) -> usize {
        self.looks.get() + self.reads.get()
    }

    fn text_calls(&self) -> usize {
        self.reads.get()
    }
}

impl ClipboardWatcher for FakeClipboard {
    fn change_id(&self) -> Result<u64, String> {
        self.looks.set(self.looks.get() + 1);
        match self.broken.borrow().clone() {
            Some(why) => Err(why),
            None => Ok(self.id.get()),
        }
    }

    fn marker(&self) -> Option<String> {
        self.looks.set(self.looks.get() + 1);
        self.marker.borrow().clone()
    }

    fn text(&self) -> Option<String> {
        self.reads.set(self.reads.get() + 1);
        let text = self.text.borrow().clone();
        match self.on_read.replace(OnRead::Nothing) {
            OnRead::Nothing => {}
            OnRead::NewChange => self.id.set(self.id.get() + 1),
            OnRead::Marker => *self.marker.borrow_mut() = Some("org.nspasteboard.ConcealedType".into()),
        }
        text
    }

    fn is_peek_copy(&self) -> bool {
        self.looks.set(self.looks.get() + 1);
        self.peek.get()
    }

    fn reoffers(&self) -> bool {
        self.reoffers.get()
    }
}

#[test]
fn off_reads_nothing() {
    let clip = FakeClipboard::new(1, "docs/a.md");
    let mut poll = Poll::paused();
    clip.copy("docs/b.md");
    assert_eq!(selected_text(&mut poll, &clip, false), Ok(None));
    assert_eq!(clip.calls(), 0, "no change_id, marker, text or is_peek_copy call while off");
}

#[test]
fn turning_on_takes_a_fresh_baseline() {
    let clip = FakeClipboard::new(1, "docs/a.md");
    let mut poll = Poll::paused();
    clip.copy("docs/b.md"); // made while off
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None), "baseline only");
    assert_eq!(clip.text_calls(), 0);
    clip.copy("docs/c.md");
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("docs/c.md".into())));
}

#[test]
fn a_marked_change_is_skipped_unread() {
    let clip = FakeClipboard::new(1, "x");
    let mut poll = Poll::new(&clip).unwrap();
    clip.copy_marked("not-a-real-secret", "org.nspasteboard.ConcealedType");
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    assert_eq!(clip.text_calls(), 0);
}

#[test]
fn a_change_during_the_read_is_dropped() {
    let clip = FakeClipboard::new(1, "x");
    let mut poll = Poll::new(&clip).unwrap();
    clip.copy("docs/a.md");
    clip.on_read.set(OnRead::NewChange); // another copy lands while text() runs
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    // the newer change is seen on the next look
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("docs/a.md".into())));
}

#[test]
fn a_marker_appearing_during_the_read_drops_the_text() {
    let clip = FakeClipboard::new(1, "x");
    let mut poll = Poll::new(&clip).unwrap();
    clip.copy("docs/a.md");
    clip.on_read.set(OnRead::Marker); // the same change gains a marker while text() runs
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None), "and it is not read again");
}

#[test]
fn the_same_text_again_is_no_change_where_copies_are_offered_again() {
    let clip = FakeClipboard::new(1, "x");
    clip.reoffers.set(true);
    let mut poll = Poll::new(&clip).unwrap();
    clip.copy("docs/a.md");
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("docs/a.md".into())));
    clip.copy("docs/a.md"); // a clipboard manager offers it again
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    clip.copy("docs/b.md");
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("docs/b.md".into())));
}

#[test]
fn the_same_text_copied_again_opens_again_elsewhere() {
    // macOS and Windows count copies: selecting the same path twice is two selections
    let clip = FakeClipboard::new(1, "x");
    let mut poll = Poll::new(&clip).unwrap();
    clip.copy("docs/a.md");
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("docs/a.md".into())));
    clip.copy("docs/a.md");
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("docs/a.md".into())));
}

#[test]
fn watch_poll_uses_change_id() {
    // the first id does not count
    let clip = FakeClipboard::new(u64::MAX, "copied before peek started");
    let mut poll = Poll::new(&clip).unwrap();
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    // a change of id is a change, whichever way it goes
    clip.id.set(3);
    *clip.text.borrow_mut() = Some("docs/a.md".into());
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("docs/a.md".to_string())));
    assert_eq!(clip.reads.get(), 1);
    // peek's own copy yields no text, and reads none
    clip.copy_from_peek("docs/b.md");
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    assert_eq!(clip.reads.get(), 1);
    // a change while select to open is disabled reads no text
    clip.copy("docs/c.md");
    assert_eq!(selected_text(&mut poll, &clip, false), Ok(None));
    assert_eq!(clip.reads.get(), 1);
}

#[test]
fn poll_ignores_what_was_there_and_reads_only_after_a_change() {
    let clip = FakeClipboard::new(7, "copied before peek started");
    let mut poll = Poll::new(&clip).unwrap();
    assert!(!poll.changed(&clip).unwrap());
    assert!(!poll.changed(&clip).unwrap());
    clip.copy("docs/a.md");
    assert!(poll.changed(&clip).unwrap());
    assert!(!poll.changed(&clip).unwrap());
    // Polling looks at the count only; the text is read by the caller, once per change.
    assert_eq!(clip.reads.get(), 0);
}

#[test]
fn peek_copies_do_not_open_files() {
    let clip = FakeClipboard::new(1, "before");
    let mut poll = Poll::new(&clip).unwrap();
    clip.copy_from_peek("docs/a.md");
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    assert_eq!(clip.reads.get(), 0);
    clip.copy("docs/a.md");
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("docs/a.md".to_string())));
    // nothing changed since
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
}

#[test]
fn select_to_open_off_reads_nothing() {
    let clip = FakeClipboard::new(1, "before");
    let mut poll = Poll::new(&clip).unwrap();
    clip.copy("docs/a.md");
    assert_eq!(selected_text(&mut poll, &clip, false), Ok(None));
    assert_eq!(clip.reads.get(), 0);
    // the change was used up: turning select to open on does not bring it back
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    assert_eq!(clip.reads.get(), 0);
}

#[test]
fn a_clipboard_that_cannot_be_seen_ends_the_poll() {
    let clip = FakeClipboard::new(1, "before");
    *clip.broken.borrow_mut() = Some("the host has stopped".into());
    assert_eq!(Poll::new(&clip).err(), Some("the host has stopped".to_string()), "at the start");

    *clip.broken.borrow_mut() = None;
    let mut poll = Poll::new(&clip).unwrap();
    clip.copy("docs/a.md");
    *clip.broken.borrow_mut() = Some("the host has stopped".into());
    assert_eq!(selected_text(&mut poll, &clip, true), Err("the host has stopped".to_string()), "on a tick");
    assert_eq!(clip.reads.get(), 0, "nothing read from a broken clipboard");
}

#[test]
fn turning_select_to_open_on_says_why_its_watcher_cannot_run() {
    use peek::cli::link::select_notice;
    // what the last watcher wrote (`cli::watch`'s log): its last line decides
    let unseen = "1700000000000 clipboard unavailable: select to open is not available here: no X11 or Wayland \
                  clipboard: no display; exiting\n";
    let on = select_notice(true, unseen);
    assert!(on.starts_with("Select to open: on, but its watcher cannot run:"), "{on}");
    assert!(on.contains("no X11 or Wayland clipboard: no display"), "{on}");
    assert!(!on.contains("; exiting"), "{on}");
    // a watcher that started (or ran and left otherwise), and no log at all, say what they always said
    assert_eq!(select_notice(true, "1700000000000 started\n"), "Select to open: on");
    let earlier = format!("{unseen}1700000000500 started\n");
    assert_eq!(select_notice(true, &earlier), "Select to open: on", "only the last line counts");
    assert_eq!(select_notice(true, ""), "Select to open: on");
    assert_eq!(select_notice(false, unseen), "Select to open: off", "turning it off says only that");
}


#[test]
fn paths_on_screen_lists_files_bottom_first() {
    let repo = Repo::new();
    let a = repo.file("docs/a.md", b"# a\n");
    let b = repo.file("src/b.rs", b"fn main() {}\n");
    let screen = "$ ls\ndocs/a.md\nerror at (src/b.rs:12), see above\n$ ";
    assert_eq!(paths_on_screen(screen, &repo.ctx()), vec![(b, Some(12)), (a, None)]);
}

#[test]
fn paths_on_screen_merges_duplicates() {
    let repo = Repo::new();
    let a = repo.file("docs/a.md", b"# a\n");
    let b = repo.file("docs/b.md", b"# b\n");
    let screen = "docs/a.md\ndocs/b.md\n\"docs/a.md\" docs/a.md";
    assert_eq!(paths_on_screen(screen, &repo.ctx()), vec![(a, None), (b, None)], "the lowest showing counts");
}

#[test]
fn paths_on_screen_skips_words_and_web_addresses() {
    let repo = Repo::new();
    repo.file("LICENSE", b"text\n");
    repo.file("peek", b"text\n");
    repo.file("a.md", b"# a\n");
    repo.file("bin.dat", b"\x00\x01\x02");
    let screen = "peek LICENSE https://x.y/a.md bin.dat missing/c.md";
    assert_eq!(paths_on_screen(screen, &repo.ctx()), Vec::new());
}

#[test]
fn pick_list_keeps_the_newest_twenty() {
    let repo = Repo::new();
    let names: Vec<String> = (1..=30).map(|i| format!("notes/n{i:02}.md")).collect();
    let files: Vec<PathBuf> = names.iter().map(|n| repo.file(n, b"# n\n")).collect();
    let found = paths_on_screen(&names.join("\n"), &repo.ctx());
    assert_eq!(found.len(), PICK_MAX);
    let newest: Vec<(PathBuf, Option<u32>)> = files.iter().rev().take(PICK_MAX).map(|f| (f.clone(), None)).collect();
    assert_eq!(found, newest, "the bottom twenty, the lowest first");
}
