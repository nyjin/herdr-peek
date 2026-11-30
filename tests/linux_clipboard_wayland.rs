//! The select-to-open watcher on a real Wayland compositor (`linux::wayland_watch`): a headless `sway` each test
//! starts (wlroots' data-control protocol), with `wl-copy` and a data-control source this test plays itself as the
//! programs that copy (it offers the MIME types a case needs and records which ones it is asked to send). Skipped
//! without `sway`; the Linux image of `scripts/test-linux.sh` has `sway` and `wl-clipboard`. The tests take turns:
//! each sets `WAYLAND_DISPLAY` for the process.
#![cfg(target_os = "linux")]

use peek::base::platform::ClipboardWatcher;
use peek::cli::watch::{selected_text, Poll};
use peek::linux::clip_watch::MARKER;
use peek::linux::wayland_watch::wayland_watcher;
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_registry::WlRegistry, wl_seat::WlSeat};
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};

static TURN: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// A headless `sway` this test started, its display set in `WAYLAND_DISPLAY`; ended, with any `wl-copy` still serving,
/// when dropped.
struct Sway {
    child: Child,
    _runtime: tempfile::TempDir,
}

impl Drop for Sway {
    fn drop(&mut self) {
        let _ = Command::new("pkill").args(["-x", "wl-copy"]).status();
        let _ = self.child.kill();
        let _ = self.child.wait();
        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::remove_var("XDG_RUNTIME_DIR");
    }
}

/// Starts `sway` headless; `None` when there is none. sway refuses to run as root, so as root (the Linux image) it
/// runs as `nobody` through `setpriv`.
fn sway(name: &str) -> Option<Sway> {
    if Command::new("sway").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_err() {
        eprintln!("{name}: skipped, no sway");
        return None;
    }
    let runtime = tempfile::tempdir().unwrap();
    let config = runtime.path().join("config");
    std::fs::write(&config, "").unwrap();
    // SAFETY: geteuid(2) cannot fail and touches no memory.
    let mut cmd = if unsafe { libc::geteuid() } == 0 {
        std::os::unix::fs::chown(runtime.path(), Some(65534), Some(65534)).unwrap();
        let mut cmd = Command::new("setpriv");
        cmd.args(["--reuid=65534", "--regid=65534", "--clear-groups", "sway"]);
        cmd
    } else {
        Command::new("sway")
    };
    let child = cmd
        .arg("-c")
        .arg(&config)
        .env("WLR_BACKENDS", "headless")
        .env("WLR_LIBINPUT_NO_DEVICES", "1")
        .env("WLR_RENDERER", "pixman")
        .env("XDG_RUNTIME_DIR", runtime.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let server = Sway { child, _runtime: runtime };
    let dir = server._runtime.path().to_path_buf();
    let display = until_some(|| socket_in(&dir)).expect("sway made no Wayland socket");
    std::env::set_var("XDG_RUNTIME_DIR", &dir);
    std::env::set_var("WAYLAND_DISPLAY", display);
    Some(server)
}

/// The Wayland socket's name in `dir` (`wayland-1`), once it is there.
fn socket_in(dir: &Path) -> Option<String> {
    std::fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let name = e.file_name().into_string().ok()?;
        (name.starts_with("wayland-") && !name.ends_with(".lock")).then_some(name)
    })
}

/// `f`'s first `Some` within 5 s, asked every 10 ms.
fn until_some<T>(f: impl Fn() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(v) = f() {
            return Some(v);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    f()
}

/// Waits until the watcher has counted a copy after `before`.
fn counted(clip: &dyn ClipboardWatcher, before: u64) {
    assert!(until_some(|| (clip.change_id().unwrap() != before).then_some(())).is_some(), "no new selection seen");
}

fn wl_copy(args: &[&str], stdin: &[u8]) {
    let mut child = Command::new("wl-copy").args(args).stdin(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    assert!(child.wait().unwrap().success());
}

/// A program that copies through data-control: it offers `types`, sends `text` for whichever it is asked, and records
/// the types it was asked to send. It serves until the compositor ends.
struct Copier {
    asked: Arc<Mutex<Vec<String>>>,
}

struct CopierState {
    asked: Arc<Mutex<Vec<String>>>,
    text: String,
}

impl Copier {
    fn offer(types: &[&str], text: &str) -> Copier {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mut state = CopierState { asked: asked.clone(), text: text.to_string() };
        let types: Vec<String> = types.iter().map(|t| t.to_string()).collect();
        let (ready_tx, ready) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let conn = Connection::connect_to_env().unwrap();
            let (globals, mut queue) = registry_queue_init::<CopierState>(&conn).unwrap();
            let qh = queue.handle();
            let seat: WlSeat = globals.bind(&qh, 1..=1, ()).unwrap();
            let manager: ZwlrDataControlManagerV1 = globals.bind(&qh, 1..=2, ()).unwrap();
            let device = manager.get_data_device(&seat, &qh, ());
            let source = manager.create_data_source(&qh, ());
            for t in &types {
                source.offer(t.clone());
            }
            device.set_selection(Some(&source));
            queue.roundtrip(&mut state).unwrap();
            ready_tx.send(()).unwrap();
            while queue.blocking_dispatch(&mut state).is_ok() {}
        });
        ready.recv().unwrap();
        Copier { asked }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Dispatch<ZwlrDataControlSourceV1, ()> for CopierState {
    fn event(
        state: &mut Self,
        _: &ZwlrDataControlSourceV1,
        event: zwlr_data_control_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_source_v1::Event::Send { mime_type, fd } = event {
            state.asked.lock().unwrap().push(mime_type);
            let _ = std::fs::File::from(fd).write_all(state.text.as_bytes());
        }
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for CopierState {
    fn event(
        _: &mut Self,
        _: &ZwlrDataControlDeviceV1,
        _: zwlr_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(CopierState, ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

macro_rules! no_events {
    ($($proxy:ty, $data:ty);*) => {$(
        impl Dispatch<$proxy, $data> for CopierState {
            fn event(_: &mut Self, _: &$proxy, _: <$proxy as Proxy>::Event, _: &$data, _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}

no_events!(WlRegistry, GlobalListContents; WlSeat, (); ZwlrDataControlManagerV1, (); ZwlrDataControlOfferV1, ());

const TEXT: &str = "text/plain;charset=utf-8";

#[test]
fn wl_copy_text_is_read() {
    let _turn = turn();
    let Some(_sway) = sway("wl_copy_text_is_read") else { return };
    let dir = tempfile::tempdir().unwrap();
    let clip = wayland_watcher(dir.path().join("copy-mark")).unwrap();
    let mut poll = Poll::new(&clip).unwrap();
    let before = clip.change_id().unwrap();
    wl_copy(&["docs/a.md"], b"");
    counted(&clip, before);
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("docs/a.md".to_string())));
}

#[test]
fn an_unmarked_copy_is_read() {
    let _turn = turn();
    let Some(_sway) = sway("an_unmarked_copy_is_read") else { return };
    let dir = tempfile::tempdir().unwrap();
    let clip = wayland_watcher(dir.path().join("copy-mark")).unwrap();
    let mut poll = Poll::new(&clip).unwrap();
    let before = clip.change_id().unwrap();
    let copier = Copier::offer(&[TEXT], "docs/b.md");
    counted(&clip, before);
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("docs/b.md".to_string())));
    assert_eq!(copier.asked(), vec![TEXT.to_string()]);
}

#[test]
fn a_marked_copy_is_skipped_unread() {
    let _turn = turn();
    let Some(_sway) = sway("a_marked_copy_is_skipped_unread") else { return };
    let dir = tempfile::tempdir().unwrap();
    let clip = wayland_watcher(dir.path().join("copy-mark")).unwrap();
    let mut poll = Poll::new(&clip).unwrap();
    let before = clip.change_id().unwrap();
    let copier = Copier::offer(&[TEXT, MARKER], "not-a-real-secret");
    counted(&clip, before);
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(copier.asked(), Vec::<String>::new());
}

#[test]
fn nothing_is_asked_while_off() {
    let _turn = turn();
    let Some(_sway) = sway("nothing_is_asked_while_off") else { return };
    let dir = tempfile::tempdir().unwrap();
    let clip = wayland_watcher(dir.path().join("copy-mark")).unwrap();
    let mut poll = Poll::paused();
    let before = clip.change_id().unwrap();
    let copier = Copier::offer(&[TEXT], "docs/b.md");
    counted(&clip, before);
    assert_eq!(selected_text(&mut poll, &clip, false), Ok(None));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(copier.asked(), Vec::<String>::new());
}

#[test]
fn non_text_copy_gives_no_text() {
    let _turn = turn();
    let Some(_sway) = sway("non_text_copy_gives_no_text") else { return };
    let dir = tempfile::tempdir().unwrap();
    let clip = wayland_watcher(dir.path().join("copy-mark")).unwrap();
    let mut poll = Poll::new(&clip).unwrap();
    let before = clip.change_id().unwrap();
    wl_copy(&["--type", "image/png"], &[0x89, b'P', b'N', b'G']);
    counted(&clip, before);
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    // and an emptied clipboard
    let before = clip.change_id().unwrap();
    wl_copy(&["--clear"], b"");
    counted(&clip, before);
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
}
