//! peek in WSL (`wsl/`) against fakes, since no Windows runs here: the PowerShell host's line protocol and restart
//! rule against `tests/fixtures/wsl_fake_powershell.sh` (the real `powershell.exe` is checked by hand, Task 14's
//! checklist), the Windows clipboard and settings over it, and the opener with a fake `wslpath`.
use base64::Engine;
use peek::base::platform::{ClipboardWatcher, CopyHandler, Opener, Png, System, SystemValues};
use peek::cli::watch::{selected_text, Poll};
use peek::wsl::clipboard::WinClipboard;
use peek::wsl::host::{powershell, Host, SCRIPT};
use peek::wsl::opener::WslOpener;
use peek::wsl::system::WinSystem;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn b64(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text)
}

/// The fake host keeping its state in `dir`, with `env` set on its command.
fn fake(dir: &Path, env: &[(&str, &str)]) -> Command {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wsl_fake_powershell.sh");
    let mut cmd = Command::new("sh");
    cmd.arg(script).env("FAKE_DIR", dir);
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd
}

fn host(dir: &Path, env: &[(&str, &str)]) -> Arc<Mutex<Host>> {
    Arc::new(Mutex::new(Host::start(fake(dir, env)).unwrap()))
}

fn lines(dir: &Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join(name)).unwrap_or_default().lines().map(str::to_string).collect()
}

#[test]
fn request_round_trips_with_the_fake_host() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Host::start(fake(dir.path(), &[])).unwrap();
    // The fake ends its replies in CR LF, as `powershell.exe` does: a reply comes back without them.
    assert_eq!(host.request("SEQ").unwrap(), "OK 0");
    assert_eq!(host.request(&format!("SET {}", b64("a.md"))).unwrap(), "OK");
    assert_eq!(host.request("SEQ").unwrap(), "OK 1");
    assert_eq!(host.request("GET").unwrap(), format!("OK {}", b64("a.md")));
    assert_eq!(host.call("SEQ"), Ok("1".to_string()));
    assert_eq!(host.call("NOPE"), Err("unknown request: NOPE".to_string()), "an ERR reply carries its message");
    assert_eq!(lines(dir.path(), "starts").len(), 1, "one process for every request");
}

#[test]
fn text_with_newlines_and_korean_survives_base64() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &[]);
    let clip = WinClipboard::new(host.clone(), dir.path().join("copy-mark"));
    // Korean on purpose: the text must cross the line protocol whole, multi-byte UTF-8 and line breaks included.
    let text = "첫 줄\n둘째 줄 with spaces\n\ttabbed";
    CopyHandler::<str>::copy(&clip, text).unwrap();
    let sent = lines(dir.path(), "asked").pop().unwrap();
    assert!(sent.starts_with("SET ") && !sent[4..].contains(' '), "one line, base64: {sent:?}");
    clip.change_id().unwrap();
    assert_eq!(clip.text().as_deref(), Some(text));
}

#[test]
fn host_restarts_once_after_exit() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Host::start(fake(dir.path(), &[("FAKE_EXIT_AFTER", "1")])).unwrap();
    assert_eq!(host.request("SEQ").unwrap(), "OK 0", "the first instance answers, then exits");
    assert_eq!(host.request("SEQ").unwrap(), "OK 0", "the second request starts the host again");
    assert_eq!(lines(dir.path(), "starts").len(), 2);
    assert!(host.request("SEQ").is_err(), "an exit right after a restart is not restarted again");
    assert!(host.request("SEQ").is_err(), "and the host stays stopped");
    assert_eq!(lines(dir.path(), "starts").len(), 2, "no third start");
}

#[test]
fn host_restarts_again_after_a_clean_reply() {
    // Each instance answers twice: an answer from a host that was not just restarted earns the next exit a restart,
    // so a watcher running for days survives Windows sleeping more than once.
    let dir = tempfile::tempdir().unwrap();
    let mut host = Host::start(fake(dir.path(), &[("FAKE_EXIT_AFTER", "2")])).unwrap();
    for n in 0..6 {
        assert_eq!(host.request("SEQ").unwrap(), "OK 0", "request {n}");
    }
    assert_eq!(lines(dir.path(), "starts").len(), 3);
}

#[test]
fn a_host_that_does_not_answer_gives_err() {
    let dir = tempfile::tempdir().unwrap();
    // Each instance answers once, then hangs on the next request.
    let mut host = Host::start(fake(dir.path(), &[("FAKE_SILENT", "1")])).unwrap();
    host.set_timeout(Duration::from_millis(200));
    assert_eq!(host.request("SEQ").unwrap(), "OK 0");
    let err = host.request("SEQ").unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::TimedOut, "{err}");
    // A hung host is ended, and the request is not sent again (a fresh host would wait on the same clipboard): one
    // wait, not two. Nothing is sent to it again, so `asked` holds the two lines.
    assert_eq!(lines(dir.path(), "asked"), ["SEQ", "SEQ"]);
    assert!(!host.stopped(), "the next request may start a fresh host");
    // The next request starts it (that spends the restart) and it answers; then it hangs too, and has stopped.
    assert_eq!(host.request("SEQ").unwrap(), "OK 0");
    let again = host.request("SEQ").unwrap_err();
    assert_eq!(again.kind(), std::io::ErrorKind::TimedOut, "{again}");
    assert!(host.stopped());
    let stopped = host.request("SEQ").unwrap_err();
    assert_eq!(stopped.kind(), std::io::ErrorKind::NotConnected, "{stopped}");
}

#[test]
fn a_fresh_host_gets_the_long_bound_for_its_first_reply() {
    // The viewer's host waits 3 s at most (here 200 ms), but a just-started PowerShell compiles its Add-Type first:
    // its first reply gets the long bound, so a cold start is no timeout. Each reply here takes 0.5 s.
    let dir = tempfile::tempdir().unwrap();
    let mut host = Host::start(fake(dir.path(), &[("FAKE_DELAY", "0.5")])).unwrap();
    host.set_timeout(Duration::from_millis(200));
    assert_eq!(host.request("SEQ").unwrap(), "OK 0", "the first reply, under the long bound");
    let err = host.request("SEQ").unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::TimedOut, "later replies get the short one: {err}");
    // the next request starts a fresh host, whose first reply has the long bound again
    assert_eq!(host.request("SEQ").unwrap(), "OK 0", "a restarted host is cold too");
}

#[test]
fn a_stray_line_does_not_shift_the_replies() {
    // The fake writes a line that is no reply (a PowerShell warning) before each reply.
    let dir = tempfile::tempdir().unwrap();
    let mut host = Host::start(fake(dir.path(), &[("FAKE_STRAY", "1")])).unwrap();
    assert_eq!(host.request("SEQ").unwrap(), "OK 0");
    assert_eq!(host.request(&format!("SET {}", b64("a.md"))).unwrap(), "OK");
    assert_eq!(host.request("SEQ").unwrap(), "OK 1");
}

#[test]
fn seq_is_the_change_id() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &[]);
    let clip = WinClipboard::new(host.clone(), dir.path().join("copy-mark"));
    assert_eq!(clip.change_id().unwrap(), 0);
    host.lock().unwrap().request(&format!("SET {}", b64("x"))).unwrap();
    host.lock().unwrap().request(&format!("SET {}", b64("x"))).unwrap();
    assert_eq!(clip.change_id().unwrap(), 2, "Windows counts every write, the same text too");
    assert!(lines(dir.path(), "asked").iter().all(|l| l != "GET" && l != "LOOK"), "the change id reads no text");
}

#[test]
fn a_stopped_host_is_an_error_from_change_id() {
    let dir = tempfile::tempdir().unwrap();
    // A host that dies at every request: its exit is restarted once, the new one dies too, so it has stopped.
    let clip = WinClipboard::new(host(dir.path(), &[("FAKE_DIE", "1")]), dir.path().join("copy-mark"));
    let err = clip.change_id().unwrap_err();
    assert!(err.contains("PowerShell host"), "{err}");
    assert!(clip.change_id().is_err(), "and stays an error");

    // One exit is restarted, so the watcher sees no error: the host still answers.
    let restarted = WinClipboard::new(host(dir.path(), &[("FAKE_EXIT_AFTER", "1")]), dir.path().join("copy-mark"));
    assert_eq!(restarted.change_id(), Ok(0));
    assert_eq!(restarted.change_id(), Ok(0), "answered by the restarted host");
}

#[test]
fn a_look_reads_the_text_once() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &[]);
    let clip = WinClipboard::new(host.clone(), dir.path().join("copy-mark"));
    host.lock().unwrap().request(&format!("SET {}", b64("notes.md"))).unwrap();
    clip.change_id().unwrap();
    assert!(!clip.is_peek_copy());
    assert_eq!(clip.text().as_deref(), Some("notes.md"));
    assert_eq!(lines(dir.path(), "asked").iter().filter(|l| *l == "LOOK").count(), 1, "one LOOK for one SEQ");
    assert!(lines(dir.path(), "asked").iter().all(|l| l != "GET"));
    host.lock().unwrap().request(&format!("SET {}", b64("other.md"))).unwrap();
    clip.change_id().unwrap();
    assert_eq!(clip.text().as_deref(), Some("other.md"), "a new sequence number reads the text again");
}

#[test]
fn a_marked_copy_gives_its_format_and_no_text() {
    let dir = tempfile::tempdir().unwrap();
    let clip = WinClipboard::new(host(dir.path(), &[]), dir.path().join("copy-mark"));
    std::fs::write(dir.path().join("seq"), "7\n").unwrap();
    std::fs::write(dir.path().join("text"), b64("not-a-real-secret")).unwrap();
    std::fs::write(dir.path().join("marker"), "ExcludeClipboardContentFromMonitorProcessing").unwrap();
    assert_eq!(clip.change_id(), Ok(7));
    assert_eq!(clip.marker().as_deref(), Some("ExcludeClipboardContentFromMonitorProcessing"));
    assert_eq!(clip.text(), None);
    assert!(!clip.is_peek_copy());
    assert_eq!(lines(dir.path(), "asked").iter().filter(|l| *l == "LOOK").count(), 1, "one LOOK for the change");
}

#[test]
fn an_unmarked_copy_gives_no_format_and_its_text_from_one_look() {
    let dir = tempfile::tempdir().unwrap();
    let clip = WinClipboard::new(host(dir.path(), &[]), dir.path().join("copy-mark"));
    std::fs::write(dir.path().join("seq"), "7\n").unwrap();
    std::fs::write(dir.path().join("text"), b64("docs/a.md")).unwrap();
    assert_eq!(clip.change_id(), Ok(7));
    assert_eq!(clip.marker(), None);
    assert_eq!(clip.text().as_deref(), Some("docs/a.md"));
    assert_eq!(lines(dir.path(), "asked").iter().filter(|l| *l == "LOOK").count(), 1, "one LOOK for the change");
}

#[test]
fn a_copy_between_the_change_and_the_read_is_seen_once() {
    let dir = tempfile::tempdir().unwrap();
    let host = host(dir.path(), &[]);
    let clip = WinClipboard::new(host.clone(), dir.path().join("copy-mark"));
    let mut poll = Poll::new(&clip).unwrap();
    host.lock().unwrap().request(&format!("SET {}", b64("a.md"))).unwrap();
    // The tick's SEQ sees 1; another program copies before the text is read, so LOOK answers 2 and b.md.
    assert!(poll.changed(&clip).unwrap());
    std::fs::write(dir.path().join("text"), b64("b.md")).unwrap();
    std::fs::write(dir.path().join("seq"), "2\n").unwrap();
    assert_eq!(clip.text().as_deref(), Some("b.md"));
    // The next tick's SEQ is that 2, already read: no change, so b.md is not opened twice.
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(None));
    host.lock().unwrap().request(&format!("SET {}", b64("c.md"))).unwrap();
    assert_eq!(selected_text(&mut poll, &clip, true), Ok(Some("c.md".to_string())), "a later copy is a change");
}

#[test]
fn own_copy_is_recognised_across_instances_with_windows_line_ends() {
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("state").join("copy-mark");
    let viewer = WinClipboard::new(host(dir.path(), &[]), mark.clone());
    let watcher = WinClipboard::new(host(dir.path(), &[]), mark);

    watcher.change_id().unwrap();
    assert!(!watcher.is_peek_copy(), "no mark yet");
    CopyHandler::<str>::copy(&viewer, "line one\nline two").unwrap();
    watcher.change_id().unwrap();
    assert!(watcher.is_peek_copy(), "the viewer's copy, seen by the watcher");

    // Windows hands the same text back with CR LF line ends.
    std::fs::write(dir.path().join("text"), b64("line one\r\nline two")).unwrap();
    std::fs::write(dir.path().join("seq"), "7\n").unwrap();
    watcher.change_id().unwrap();
    assert!(watcher.is_peek_copy(), "the same copy with Windows line ends");

    std::fs::write(dir.path().join("text"), b64("line one\r\nline 2")).unwrap();
    std::fs::write(dir.path().join("seq"), "8\n").unwrap();
    watcher.change_id().unwrap();
    assert!(!watcher.is_peek_copy(), "another program's text");
}

#[test]
fn a_mark_that_cannot_be_written_fails_the_copy_and_sends_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("state");
    std::fs::write(&blocker, "").unwrap();
    let clip = WinClipboard::new(host(dir.path(), &[]), blocker.join("copy-mark"));
    assert!(CopyHandler::<str>::copy(&clip, "words").is_err());
    assert!(lines(dir.path(), "asked").iter().all(|l| !l.starts_with("SET")));
}

/// A `wslpath` that answers `C:\fake` and the path it was given: `wslpath -w <path>`.
fn fake_wslpath() -> Vec<String> {
    vec!["sh".into(), "-c".into(), r"printf 'C:\\fake%s\n' $2".into(), "sh".into()]
}

#[test]
fn png_copy_sends_the_windows_path() {
    let dir = tempfile::tempdir().unwrap();
    let clip = WinClipboard::new(host(dir.path(), &[]), dir.path().join("copy-mark")).with_wslpath(fake_wslpath());
    // Korean on purpose: the path goes as base64, so no console code page can garble a Korean folder name.
    CopyHandler::<Png>::copy(&clip, &Png(PathBuf::from("/tmp/스크린샷/shot.png"))).unwrap();
    let sent = std::fs::read_to_string(dir.path().join("png")).unwrap();
    assert!(sent.is_ascii(), "{sent:?}");
    let decoded = base64::engine::general_purpose::STANDARD.decode(sent).unwrap();
    assert_eq!(String::from_utf8(decoded).unwrap(), r"C:\fake/tmp/스크린샷/shot.png");

    let failing = WinClipboard::new(host(dir.path(), &[]), dir.path().join("copy-mark"))
        .with_wslpath(vec!["sh".into(), "-c".into(), "exit 1".into()]);
    assert!(CopyHandler::<Png>::copy(&failing, &Png(PathBuf::from("/tmp/x.png"))).is_err(), "wslpath failed");
}

fn values(dark: bool, double_click_ms: f64) -> SystemValues {
    SystemValues { scales: vec![1.0, 2.0], dpr: 1.0, dark, double_click_ms, default_font_pt: Some(14.0) }
}

#[test]
fn win_system_reads_the_theme_and_double_click() {
    let dir = tempfile::tempdir().unwrap();
    let system = WinSystem::new(host(dir.path(), &[("FAKE_DARK", "1"), ("FAKE_DBLCLICK", "350")]));
    assert_eq!(system.values(), values(true, 350.0));
    let light = WinSystem::new(host(dir.path(), &[("FAKE_DARK", "0"), ("FAKE_DBLCLICK", "0")]));
    assert_eq!(light.values(), values(false, 500.0), "a zero interval is no setting");
    let unset = WinSystem::new(host(dir.path(), &[]));
    assert_eq!(unset.values(), values(false, 500.0), "ERR answers give the defaults");
}

/// A command that writes its last argument to `record` and exits with `code`.
fn recorder(record: &Path, code: u8) -> Vec<String> {
    let line = format!("printf '%s' \"$1\" > '{}'; exit {code}", record.display());
    vec!["sh".into(), "-c".into(), line, "sh".into()]
}

#[test]
fn wsl_opener_translates_file_targets() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("opened");
    let opener = WslOpener::explorer(recorder(&record, 0), fake_wslpath());

    opener.open("/home/me/notes/page.html").unwrap();
    assert_eq!(std::fs::read_to_string(&record).unwrap(), r"C:\fake/home/me/notes/page.html", "for explorer.exe");
    opener.open("https://example.com/a?b=c").unwrap();
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "https://example.com/a?b=c", "a web address as it is");
    opener.open("mailto:someone@example.com").unwrap();
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "mailto:someone@example.com");

    let no_wslpath = WslOpener::explorer(recorder(&record, 0), vec!["sh".into(), "-c".into(), "exit 1".into()]);
    assert!(no_wslpath.open("/home/me/a.pdf").is_err(), "a path wslpath cannot translate");

    // wslview translates a Linux path itself: it gets the path as it is.
    let wslview = WslOpener::wslview(recorder(&record, 0));
    wslview.open("/home/me/notes/page.html").unwrap();
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "/home/me/notes/page.html", "for wslview");
}

#[test]
fn wsl_opener_reports_failures_by_each_commands_rule() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("opened");
    assert!(WslOpener::wslview(recorder(&record, 1)).open("https://example.com").is_err());
    // explorer.exe exits 1 when it has handed the target over.
    assert!(WslOpener::explorer(recorder(&record, 1), fake_wslpath()).open("https://example.com").is_ok());
    assert!(WslOpener::explorer(recorder(&record, 0), fake_wslpath()).open("https://example.com").is_ok());
    assert!(WslOpener::explorer(recorder(&record, 2), fake_wslpath()).open("https://example.com").is_err());
    let missing = WslOpener::explorer(vec!["/nonexistent/explorer.exe".into()], fake_wslpath());
    assert!(missing.open("https://example.com").is_err());
}

#[test]
fn wsl_opener_prefers_wslview_on_path() {
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty");
    let with = dir.path().join("bin");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::create_dir_all(&with).unwrap();
    std::fs::write(with.join("wslview"), "").unwrap();
    let chosen = WslOpener::choose(&[empty.clone(), with.clone()]);
    assert_eq!(chosen.command(), [with.join("wslview").display().to_string()]);
    assert_eq!(WslOpener::choose(&[empty]).command(), ["explorer.exe".to_string()]);
}

#[test]
fn the_powershell_command_carries_the_script() {
    let cmd = powershell("powershell.exe");
    let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    let at = args.iter().position(|a| a == "-EncodedCommand").expect("-EncodedCommand");
    let bytes = base64::engine::general_purpose::STANDARD.decode(&args[at + 1]).unwrap();
    let units: Vec<u16> = bytes.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
    assert_eq!(String::from_utf16(&units).unwrap(), SCRIPT, "the script as UTF-16LE base64");
    assert!(args.iter().any(|a| a == "-STA"), "the Windows clipboard needs a single-threaded apartment");
    assert!(args[at + 1].len() < 30_000, "under Windows' command-line limit");
    for verb in ["'SEQ'", "'LOOK'", "'GET'", "'SET'", "'SETPNG'", "'DARK'", "'DBLCLICK'"] {
        assert!(SCRIPT.contains(verb), "the script answers {verb}");
    }
    let look = &SCRIPT[SCRIPT.find("'LOOK'").unwrap()..SCRIPT.find("'GET'").unwrap()];
    let marker = look.find("ContainsData('ExcludeClipboardContentFromMonitorProcessing')").expect("LOOK checks the marker");
    assert!(marker < look.find("Get-Clipboard").unwrap(), "before it reads the text");
}
