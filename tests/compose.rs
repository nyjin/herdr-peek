//! The composition module's table (spec "The mapping"): for each `(Os, Access)` pair, which implementation each
//! trait gets and which are absent.
use peek::base::access::{Access, Os};
use peek::compose::{choose, claude_tmp_root, claude_tmpdir, Choice, ClipKind, Engine, OpenerKind, SystemKind};
use std::path::{Path, PathBuf};

const PAIRS: [(Os, Access); 8] = [
    (Os::Mac, Access::Local),
    (Os::Mac, Access::Console),
    (Os::Mac, Access::Wsl),
    (Os::Mac, Access::Ssh),
    (Os::Linux, Access::Local),
    (Os::Linux, Access::Console),
    (Os::Linux, Access::Wsl),
    (Os::Linux, Access::Ssh),
];

fn command(words: &[&str]) -> OpenerKind {
    OpenerKind::Command(words.iter().map(|w| w.to_string()).collect())
}

/// One clipboard implementation for watching and both copies.
fn every_clip(engine: Engine, system: SystemKind, clip: ClipKind, opener: OpenerKind) -> Choice {
    Choice { engine, system, watcher: Some(clip), copy_text: Some(clip), copy_image: Some(clip), opener }
}

/// The SSH and Console column: no watcher, text copied by OSC 52, no image copy, the address in a notification.
fn plain(engine: Engine, system: SystemKind) -> Choice {
    Choice {
        engine,
        system,
        watcher: None,
        copy_text: Some(ClipKind::Osc52),
        copy_image: None,
        opener: OpenerKind::Notify,
    }
}

#[test]
fn the_table() {
    use {ClipKind as C, Engine as E, SystemKind as S};
    let mac = every_clip(E::WebKit, S::Mac, C::Pasteboard, command(&["open"]));
    assert_eq!(choose(Os::Mac, Access::Local, None), mac);
    let linux = every_clip(E::Cdp, S::Desktop, C::Desktop, command(&["xdg-open"]));
    assert_eq!(choose(Os::Linux, Access::Local, None), linux);
    assert_eq!(choose(Os::Linux, Access::Wsl, None), every_clip(E::Cdp, S::Windows, C::Windows, OpenerKind::Wsl));
    assert_eq!(choose(Os::Linux, Access::Ssh, None), plain(E::Cdp, S::Plain));
    assert_eq!(choose(Os::Linux, Access::Console, None), plain(E::Cdp, S::Plain));
}

#[test]
fn a_mac_told_it_is_remote_keeps_its_engine_and_system() {
    // `PEEK_ACCESS` on a Mac (tests stand in for an SSH session): the access picks the clipboard and the opener,
    // the OS keeps WebKit and AppKit. WSL has no meaning on a Mac, so it is the Mac's own column.
    use {Engine as E, SystemKind as S};
    assert_eq!(choose(Os::Mac, Access::Ssh, None), plain(E::WebKit, S::Mac));
    assert_eq!(choose(Os::Mac, Access::Console, None), plain(E::WebKit, S::Mac));
    assert_eq!(choose(Os::Mac, Access::Wsl, None), choose(Os::Mac, Access::Local, None));
}

#[test]
fn peek_open_wins_in_every_column() {
    for (os, access) in PAIRS {
        let with = choose(os, access, Some("wslview --x"));
        assert_eq!(with.opener, command(&["wslview", "--x"]), "{os:?}/{access:?}");
        // the rest of the column stays
        assert_eq!(Choice { opener: choose(os, access, None).opener, ..with }, choose(os, access, None));
    }
}

#[test]
fn an_empty_peek_open_is_no_peek_open() {
    // as `$PEEK_OPEN` set to blanks has always been
    for (os, access) in PAIRS {
        assert_eq!(choose(os, access, Some("  ")), choose(os, access, None), "{os:?}/{access:?}");
    }
}

#[test]
fn claude_tmp_root_by_os() {
    // Claude Code keeps its per-uid temp folders under `/tmp` (`$CLAUDE_CODE_TMPDIR` aside); on macOS `/tmp` is a
    // link to `/private/tmp`, and Claude names the folder by its real path
    assert_eq!(claude_tmp_root(Os::Mac, 501, None), PathBuf::from("/private/tmp/claude-501"));
    assert_eq!(claude_tmp_root(Os::Linux, 1000, None), PathBuf::from("/tmp/claude-1000"));
}

#[test]
fn claude_code_tmpdir_moves_the_root() {
    // `$CLAUDE_CODE_TMPDIR` replaces `/tmp` on every OS, the `claude-<uid>` folder kept; empty is unset
    let dir = Path::new("/var/scratch/me");
    assert_eq!(claude_tmp_root(Os::Linux, 1000, Some(dir)), PathBuf::from("/var/scratch/me/claude-1000"));
    assert_eq!(claude_tmp_root(Os::Mac, 501, Some(Path::new("/var/scratch/me/"))), dir.join("claude-501"));
    assert_eq!(claude_tmp_root(Os::Linux, 1000, Some(Path::new(""))), PathBuf::from("/tmp/claude-1000"));
}

#[test]
fn claude_code_tmpdir_is_taken_by_its_real_path() {
    // a linked `$CLAUDE_CODE_TMPDIR` gives the folder it links to, as the default `/tmp` gives `/private/tmp` on macOS;
    // one that does not exist is taken as given, and an empty one is unset
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert_eq!(claude_tmpdir(Some(link.as_os_str())), Some(std::fs::canonicalize(&real).unwrap()));
    assert_eq!(claude_tmpdir(Some("/var/scratch/me".as_ref())), Some(PathBuf::from("/var/scratch/me")));
    assert_eq!(claude_tmpdir(Some("".as_ref())), None);
    assert_eq!(claude_tmpdir(None), None);
    // and `claude_tmp_root` stays pure: the path it is given, as it is
    assert_eq!(claude_tmp_root(Os::Linux, 7, Some(&link)), link.join("claude-7"));
}
