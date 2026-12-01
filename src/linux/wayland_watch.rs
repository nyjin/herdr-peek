//! The select-to-open watcher on Wayland, through the data-control protocol (`zwlr_data_control_manager_v1` where the
//! compositor offers it, else `ext-data-control-v1`): each copy arrives as a new offer with its MIME types and
//! no content, so the types cost no request; the text is received through the offer's pipe only when the watcher asks
//! for it (`clip_watch`), and never for an offer carrying the marker. Primary-selection offers are ignored.
//!
//! A thread owns the event queue: it collects each offer's MIME types, and on a new selection keeps that offer and its
//! types and counts a change. The watcher's thread sends `receive` on the kept offer (Wayland proxies may be used from
//! any thread) and reads the pipe, bounded by `ASK_TIMEOUT`.
use super::clip_watch::{Changes, EventClipboard, Source, ASK_TIMEOUT, MARKER};
use std::collections::HashMap;
use std::io::Read;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use wayland_client::backend::ObjectId;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_registry::WlRegistry, wl_seat::WlSeat};
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self as ext_device, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self as ext_offer, ExtDataControlOfferV1},
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self as wlr_device, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self as wlr_offer, ZwlrDataControlOfferV1},
};

/// The MIME types asked for a copy's text, best first.
const TEXT_TYPES: &[&str] = &["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];

/// The most text read from a copy (16 KiB): a longer copy is no selection to open.
const MAX_BYTES: usize = 16 * 1024;

/// The watcher on the Wayland display in `WAYLAND_DISPLAY`, peek's copies marked in `mark_file`; or why not (no
/// Wayland display, or a compositor with neither data-control protocol).
pub fn wayland_watcher(mark_file: PathBuf) -> Result<EventClipboard, String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none_or(|d| d.is_empty()) {
        return Err("no Wayland display (WAYLAND_DISPLAY is not set)".into());
    }
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| format!("Wayland: {e}"))?;
    let qh = queue.handle();
    let seat: WlSeat = globals.bind(&qh, 1..=1, ()).map_err(|_| "the Wayland compositor has no seat".to_string())?;
    // wlr-data-control first where the compositor offers both: it is the protocol peek's tests run against (the
    // test image's sway has no other). The device lives in the compositor as long as the connection: a dropped handle
    // sends no destroy.
    match globals.bind::<ZwlrDataControlManagerV1, _, _>(&qh, 1..=2, ()) {
        Ok(manager) => drop(manager.get_data_device(&seat, &qh, ())),
        Err(_) => match globals.bind::<ExtDataControlManagerV1, _, _>(&qh, 1..=1, ()) {
            Ok(manager) => drop(manager.get_data_device(&seat, &qh, ())),
            Err(_) => return Err("the Wayland compositor has no data-control protocol".into()),
        },
    }
    let changes = Changes::default();
    let current = Arc::new(Mutex::new(Current::default()));
    let mut state = State { changes: changes.clone(), current: current.clone(), pending: HashMap::new() };
    // the selection as it is now arrives at once: taken in before the watcher takes its baseline
    queue.roundtrip(&mut state).map_err(|e| format!("Wayland: {e}"))?;
    let count = changes.clone();
    std::thread::Builder::new()
        .name("peek-wayland-clipboard".into())
        .spawn(move || loop {
            if let Err(e) = queue.blocking_dispatch(&mut state) {
                count.end(format!("the Wayland connection closed: {e}"));
                return;
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(EventClipboard::new(changes, Box::new(Asker { conn, current }), mark_file))
}

/// An offer of either protocol.
enum Offer {
    Ext(ExtDataControlOfferV1),
    Wlr(ZwlrDataControlOfferV1),
}

impl Offer {
    fn id(&self) -> ObjectId {
        match self {
            Offer::Ext(o) => o.id(),
            Offer::Wlr(o) => o.id(),
        }
    }

    fn receive(&self, mime: &str, fd: std::os::fd::BorrowedFd<'_>) {
        match self {
            Offer::Ext(o) => o.receive(mime.to_string(), fd),
            Offer::Wlr(o) => o.receive(mime.to_string(), fd),
        }
    }

    fn destroy(&self) {
        match self {
            Offer::Ext(o) => o.destroy(),
            Offer::Wlr(o) => o.destroy(),
        }
    }
}

/// The selection now: its offer and MIME types (none when the clipboard is empty).
#[derive(Default)]
struct Current {
    offer: Option<Offer>,
    types: Option<Vec<String>>,
}

/// The event thread's state.
struct State {
    changes: Changes,
    current: Arc<Mutex<Current>>,
    /// The MIME types of offers announced and not yet chosen as the selection.
    pending: HashMap<ObjectId, Vec<String>>,
}

impl State {
    /// A new selection (`None`: the clipboard was emptied): kept with its types, the last one let go, and counted.
    fn select(&mut self, offer: Option<Offer>) {
        let types = offer.as_ref().map(|o| self.pending.remove(&o.id()).unwrap_or_default());
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = current.offer.take() {
            old.destroy();
        }
        *current = Current { offer, types };
        drop(current);
        self.changes.bump();
    }

    /// An offer that is not the clipboard's (the primary selection's), let go.
    fn ignore(&mut self, offer: Option<Offer>) {
        if let Some(offer) = offer {
            self.pending.remove(&offer.id());
            offer.destroy();
        }
    }
}

/// The device and offer events of one protocol: they are the same for both.
macro_rules! data_control {
    ($device:ty, $device_mod:ident, $offer:ty, $offer_mod:ident, $variant:ident) => {
        impl Dispatch<$device, ()> for State {
            fn event(
                state: &mut State,
                _: &$device,
                event: $device_mod::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<State>,
            ) {
                match event {
                    $device_mod::Event::DataOffer { id } => {
                        state.pending.insert(id.id(), Vec::new());
                    }
                    $device_mod::Event::Selection { id } => state.select(id.map(Offer::$variant)),
                    $device_mod::Event::PrimarySelection { id } => state.ignore(id.map(Offer::$variant)),
                    $device_mod::Event::Finished => {
                        state.changes.end("the Wayland compositor stopped data-control".into());
                    }
                    _ => {}
                }
            }

            event_created_child!(State, $device, [$device_mod::EVT_DATA_OFFER_OPCODE => ($offer, ())]);
        }

        impl Dispatch<$offer, ()> for State {
            fn event(
                state: &mut State,
                offer: &$offer,
                event: $offer_mod::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<State>,
            ) {
                if let $offer_mod::Event::Offer { mime_type } = event {
                    state.pending.entry(offer.id()).or_default().push(mime_type);
                }
            }
        }
    };
}

data_control!(ExtDataControlDeviceV1, ext_device, ExtDataControlOfferV1, ext_offer, Ext);
data_control!(ZwlrDataControlDeviceV1, wlr_device, ZwlrDataControlOfferV1, wlr_offer, Wlr);

/// Globals and objects with no events peek needs.
macro_rules! no_events {
    ($($proxy:ty, $data:ty);*) => {$(
        impl Dispatch<$proxy, $data> for State {
            fn event(_: &mut State, _: &$proxy, _: <$proxy as Proxy>::Event, _: &$data, _: &Connection, _: &QueueHandle<State>) {}
        }
    )*};
}

no_events!(WlRegistry, GlobalListContents; WlSeat, (); ExtDataControlManagerV1, (); ZwlrDataControlManagerV1, ());

/// Asks the kept offer, on the watcher's thread.
struct Asker {
    conn: Connection,
    current: Arc<Mutex<Current>>,
}

impl Source for Asker {
    /// The selection's MIME types, as its offer announced them: no request.
    fn types(&self) -> Option<Vec<String>> {
        self.current.lock().unwrap_or_else(|e| e.into_inner()).types.clone()
    }

    /// The selection's text, received through a pipe; checked against the marker on the same offer it asks, so a
    /// marked copy that replaced the one checked is not read either.
    fn text(&self) -> Option<String> {
        let (read, write) = pipe()?;
        {
            let current = self.current.lock().unwrap_or_else(|e| e.into_inner());
            let (offer, types) = (current.offer.as_ref()?, current.types.as_ref()?);
            if types.iter().any(|t| t == MARKER) {
                return None;
            }
            let mime = TEXT_TYPES.iter().find(|m| types.iter().any(|t| t == *m))?;
            offer.receive(mime, write.as_fd());
            self.conn.flush().ok()?;
        }
        drop(write);
        read_all(read)
    }
}

/// A pipe's read and write ends, closed on exec.
fn pipe() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: `fds` has room for the two descriptors pipe2 writes.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return None;
    }
    // SAFETY: pipe2 succeeded, so both are open descriptors this process owns alone.
    Some(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

/// Everything written to `read` until the writer closes it, within `ASK_TIMEOUT` and `MAX_BYTES`, as UTF-8; `None`
/// past either, or when nothing came.
fn read_all(read: OwnedFd) -> Option<String> {
    let deadline = Instant::now() + ASK_TIMEOUT;
    let mut file = std::fs::File::from(read);
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        let mut fd = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ms = left.as_millis().clamp(1, i32::MAX as u128) as i32;
        // SAFETY: one valid pollfd for the call's duration.
        if unsafe { libc::poll(&mut fd, 1, ms) } <= 0 {
            return None;
        }
        match file.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
        if bytes.len() > MAX_BYTES {
            return None;
        }
    }
    String::from_utf8(bytes).ok().filter(|t| !t.is_empty())
}
