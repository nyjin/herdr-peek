//! The select-to-open watcher on X11 (XWayland too): the XFixes extension tells it of every new `CLIPBOARD` owner,
//! without content, and it asks the owner for `TARGETS` (the copy's type names) and, only when no target marks the
//! copy, for `UTF8_STRING`. No request goes to the owner until the watcher asks (`clip_watch`), and none while select
//! to open is off.
//!
//! Two connections: one whose thread only waits for XFixes events and counts them, and one the watcher asks on, each
//! question bounded by `ASK_TIMEOUT` so an owner that never answers cannot hold up the watcher's loop. A copy too
//! large for one reply (`INCR`) counts as no text: select to open takes at most 1024 characters.
use super::clip_watch::{Changes, EventClipboard, Source, ASK_TIMEOUT};
use std::cell::RefCell;
use std::collections::HashMap;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::time::Instant;
use x11rb::connection::Connection;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, GetPropertyReply, Window, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

/// The most a reply may hold, in 32-bit units (16 KiB): a longer copy is no selection to open.
const MAX_LONGS: u32 = 4096;

/// The watcher on the X11 display in `DISPLAY`, peek's copies marked in `mark_file`; or why not (no display, no
/// XFixes).
pub fn x11_watcher(mark_file: PathBuf) -> Result<EventClipboard, String> {
    let changes = Changes::default();
    let events = Link::open()?;
    let no_xfixes = |e: &dyn std::fmt::Display| format!("the X server has no XFixes: {e}");
    let version = events.conn.xfixes_query_version(5, 0).map_err(|e| no_xfixes(&e))?;
    version.reply().map_err(|e| no_xfixes(&e))?;
    let mask = SelectionEventMask::SET_SELECTION_OWNER
        | SelectionEventMask::SELECTION_WINDOW_DESTROY
        | SelectionEventMask::SELECTION_CLIENT_CLOSE;
    events
        .conn
        .xfixes_select_selection_input(events.win, events.clipboard, mask)
        .map_err(|e| e.to_string())?
        .check()
        .map_err(|e| format!("XFixes refused to watch the clipboard: {e}"))?;
    let asker = Asker { link: Link::open()?, names: RefCell::new(HashMap::new()) };
    let count = changes.clone();
    std::thread::Builder::new()
        .name("peek-x11-clipboard".into())
        .spawn(move || loop {
            match events.conn.wait_for_event() {
                Ok(Event::XfixesSelectionNotify(_)) => count.bump(),
                Ok(_) => {}
                Err(e) => {
                    count.end(format!("the X11 connection closed: {e}"));
                    return;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(EventClipboard::new(changes, Box::new(asker), mark_file))
}

/// A connection with a hidden window of its own and the atoms the watcher uses.
struct Link {
    conn: RustConnection,
    win: Window,
    clipboard: Atom,
    targets: Atom,
    utf8: Atom,
    incr: Atom,
    /// Where an owner puts its answers.
    property: Atom,
}

impl Link {
    fn open() -> Result<Link, String> {
        let (conn, screen) = x11rb::connect(None).map_err(|e| format!("no X11 display: {e}"))?;
        let root = conn.setup().roots.get(screen).ok_or("the X11 display has no such screen")?.root;
        let win = conn.generate_id().map_err(|e| e.to_string())?;
        let aux = CreateWindowAux::new();
        conn.create_window(0, win, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &aux)
            .map_err(|e| e.to_string())?;
        let atom = |name: &str| -> Result<Atom, String> {
            let cookie = conn.intern_atom(false, name.as_bytes()).map_err(|e| e.to_string())?;
            Ok(cookie.reply().map_err(|e| e.to_string())?.atom)
        };
        let (clipboard, targets, utf8) = (atom("CLIPBOARD")?, atom("TARGETS")?, atom("UTF8_STRING")?);
        let (incr, property) = (atom("INCR")?, atom("PEEK_CLIPBOARD")?);
        conn.flush().map_err(|e| e.to_string())?;
        Ok(Link { conn, win, clipboard, targets, utf8, incr, property })
    }
}

/// Asks the current owner, on the watcher's thread.
struct Asker {
    link: Link,
    /// Atom names already looked up.
    names: RefCell<HashMap<Atom, String>>,
}

impl Asker {
    /// The owner's answer for `target`, in one reply; `None` when it refused, did not answer within `ASK_TIMEOUT`,
    /// or answered more than one reply holds.
    fn ask(&self, target: Atom) -> Option<GetPropertyReply> {
        let Link { conn, win, clipboard, property, incr, .. } = &self.link;
        // a late answer to an earlier question is no answer to this one
        while let Ok(Some(_)) = conn.poll_for_event() {}
        conn.delete_property(*win, *property).ok()?;
        conn.convert_selection(*win, *clipboard, target, *property, x11rb::CURRENT_TIME).ok()?;
        conn.flush().ok()?;
        let deadline = Instant::now() + ASK_TIMEOUT;
        loop {
            match conn.poll_for_event() {
                Ok(Some(Event::SelectionNotify(e))) if e.requestor == *win && e.target == target => {
                    if e.property == x11rb::NONE {
                        return None;
                    }
                    let any = AtomEnum::ANY;
                    let reply = conn.get_property(true, *win, *property, any, 0, MAX_LONGS).ok()?.reply().ok()?;
                    return (reply.bytes_after == 0 && reply.type_ != *incr).then_some(reply);
                }
                Ok(Some(_)) => continue,
                Ok(None) => {}
                Err(_) => return None,
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            let mut fd = libc::pollfd { fd: conn.stream().as_raw_fd(), events: libc::POLLIN, revents: 0 };
            let ms = left.as_millis().clamp(1, i32::MAX as u128) as i32;
            // SAFETY: one valid pollfd for the call's duration.
            unsafe { libc::poll(&mut fd, 1, ms) };
        }
    }

    /// The names of `atoms`, looked up once each.
    fn names(&self, atoms: &[Atom]) -> Option<Vec<String>> {
        let mut known = self.names.borrow_mut();
        let missing: Vec<Atom> = atoms.iter().copied().filter(|a| !known.contains_key(a)).collect();
        let cookies: Vec<_> = missing.iter().map(|a| self.link.conn.get_atom_name(*a)).collect::<Result<_, _>>().ok()?;
        for (atom, cookie) in missing.iter().zip(cookies) {
            let name = cookie.reply().ok()?.name;
            known.insert(*atom, String::from_utf8_lossy(&name).into_owned());
        }
        Some(atoms.iter().filter_map(|a| known.get(a).cloned()).collect())
    }
}

impl Source for Asker {
    fn types(&self) -> Option<Vec<String>> {
        let reply = self.ask(self.link.targets)?;
        let atoms: Vec<Atom> = reply.value32()?.collect();
        self.names(&atoms)
    }

    fn text(&self) -> Option<String> {
        let reply = self.ask(self.link.utf8)?;
        (reply.format == 8).then(|| String::from_utf8(reply.value).ok()).flatten()
    }
}
