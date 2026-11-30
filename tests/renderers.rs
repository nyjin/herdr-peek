//! The renderer table and its store (`services::renderers`): where the cache lies, which fences name which renderer,
//! the pins, and installs, removals and updates that are verified, locked, stamped and never left half written. The
//! downloads come from a server on 127.0.0.1 serving a small test renderer whose sha256s are those of its bytes.
mod common;

use common::{peek_command, serve, Reply};
use peek::services::renderers::{
    cache_dir, hold, install, last_error, remove, renderer, stamp, state, update_ticked_with, Kind, LibFile, Renderer,
    State,
};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// A Mermaid of two small files, `one` and `two`, at version 2.0.0.
static TEST: Renderer = Renderer {
    kind: Kind::Mermaid,
    version: "2.0.0",
    files: &[
        LibFile {
            npm: "mermaid@2.0.0/dist/one.js",
            local: "one.js",
            sha256: "7692c3ad3540bb803c020b3aee66cd8887123234ea0c6e7143c0add73ff431ed",
            bytes: 3,
        },
        LibFile {
            npm: "mermaid@2.0.0/dist/sub/two.js",
            local: "sub/two.js",
            sha256: "3fc4ccfe745870e2c0d99f71f30ff0656c8dedd41cc1d7d3d376b0dbe685e2f3",
            bytes: 3,
        },
    ],
};

/// The version the test renderer replaces: only its folder matters.
static OLD: Renderer = Renderer { kind: Kind::Mermaid, version: "1.0.0", files: &[] };

/// A server for `TEST`'s files; `one.js` answers `one_body`.
fn cdn(one_body: &'static [u8]) -> (String, common::Asked) {
    let (port, asked) = serve(move |path| match path {
        "/mermaid@2.0.0/dist/one.js" => Reply::Body(one_body.to_vec()),
        "/mermaid@2.0.0/dist/sub/two.js" => Reply::Body(b"two".to_vec()),
        _ => Reply::NotFound,
    });
    (format!("http://127.0.0.1:{port}/"), asked)
}

const UNREACHABLE: &str = "http://127.0.0.1:1/";

/// The stamp's time set an hour back, so a touch is seen.
fn age_stamp(cache: &Path) -> SystemTime {
    let old = SystemTime::now() - Duration::from_secs(3600);
    std::fs::create_dir_all(cache).unwrap();
    let f = std::fs::File::create(stamp(cache)).unwrap();
    f.set_modified(old).unwrap();
    old
}

fn stamped_after(cache: &Path, t: SystemTime) -> bool {
    std::fs::metadata(stamp(cache)).and_then(|m| m.modified()).is_ok_and(|m| m > t)
}

/// The names in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .map(|d| d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    out.sort();
    out
}

#[test]
fn cache_dir_follows_xdg_then_home() {
    let home = Path::new("/h");
    assert_eq!(cache_dir(Some(Path::new("/x")), home), Path::new("/x/peek/renderers"));
    assert_eq!(cache_dir(None, home), Path::new("/h/.cache/peek/renderers"));
    assert_eq!(cache_dir(Some(Path::new("")), home), Path::new("/h/.cache/peek/renderers"));
}

#[test]
fn fences_name_their_renderer() {
    assert_eq!(Kind::for_fence("mermaid"), Some(Kind::Mermaid));
    assert_eq!(Kind::for_fence("dot"), Some(Kind::Graphviz));
    assert_eq!(Kind::for_fence("graphviz"), Some(Kind::Graphviz));
    assert_eq!(Kind::for_fence("d2"), Some(Kind::D2));
    assert_eq!(Kind::for_fence("math"), Some(Kind::Math));
    assert_eq!(Kind::for_fence("rust"), None);
    // a fence's info string can carry more than the language
    assert_eq!(Kind::for_fence("mermaid title=\"x\""), Some(Kind::Mermaid));
    assert_eq!(Kind::for_fence("dot,ignore"), Some(Kind::Graphviz));
}

#[test]
fn the_table_pins_every_file() {
    for kind in Kind::ALL {
        let r = renderer(kind);
        assert_eq!(r.kind, kind);
        assert!(r.version.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())), "{kind:?}");
        assert!(!r.files.is_empty());
        for f in r.files {
            assert_eq!(f.sha256.len(), 64, "{}", f.npm);
            assert!(f.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", f.npm);
            let (package, _) = f.npm.split_once(&format!("@{}/", r.version)).expect(f.npm);
            assert!(!package.is_empty(), "{}", f.npm);
            assert!(f.bytes > 0 && !f.local.starts_with('/') && !f.local.contains(".."), "{}", f.npm);
        }
    }
    assert_eq!(renderer(Kind::Math).files.len(), 22);
}

#[test]
fn install_downloads_verifies_and_stamps() {
    let tmp = common::Temp::new();
    let cache = tmp.root.join("renderers");
    let (url, _) = cdn(b"one");
    assert_eq!(state(&cache, &TEST), State::Off);
    let t = age_stamp(&cache);
    let mut seen = Vec::new();
    install(&cache, &TEST, &url, &mut |p| seen.push(p)).unwrap();
    assert_eq!(state(&cache, &TEST), State::Ready);
    let dir = cache.join("mermaid/2.0.0");
    assert_eq!(std::fs::read(dir.join("one.js")).unwrap(), b"one");
    assert_eq!(std::fs::read(dir.join("sub/two.js")).unwrap(), b"two");
    assert!(stamped_after(&cache, t));
    assert!(seen.contains(&peek::services::renderers::Progress::Done(Kind::Mermaid)), "{seen:?}");
}

#[test]
fn a_wrong_sha256_leaves_nothing() {
    let tmp = common::Temp::new();
    let cache = tmp.root.join("renderers");
    let (url, _) = cdn(b"new");
    let e = install(&cache, &TEST, &url, &mut |_| {}).unwrap_err();
    assert!(e.to_string().contains("one.js"), "{e}");
    assert_eq!(state(&cache, &TEST), State::Off);
    assert!(!cache.join("mermaid").exists());
    assert!(names(&cache).iter().all(|n| !n.starts_with(".download-")), "{:?}", names(&cache));
}

#[test]
fn an_unreachable_cdn_leaves_nothing() {
    let tmp = common::Temp::new();
    let cache = tmp.root.join("renderers");
    assert!(install(&cache, &TEST, UNREACHABLE, &mut |_| {}).is_err());
    assert_eq!(state(&cache, &TEST), State::Off);
    assert!(!cache.join("mermaid").exists());
    assert!(names(&cache).iter().all(|n| !n.starts_with(".download-")), "{:?}", names(&cache));
}

#[test]
fn remove_deletes_every_version_and_stamps() {
    let tmp = common::Temp::new();
    let cache = tmp.root.join("renderers");
    std::fs::create_dir_all(cache.join("mermaid/1.0.0")).unwrap();
    std::fs::create_dir_all(cache.join("mermaid/2.0.0")).unwrap();
    let t = age_stamp(&cache);
    remove(&cache, Kind::Mermaid).unwrap();
    assert_eq!(state(&cache, &TEST), State::Off);
    assert!(!cache.join("mermaid").exists());
    assert!(stamped_after(&cache, t));
}

#[test]
fn update_fetches_the_pin_of_a_ticked_renderer() {
    let tmp = common::Temp::new();
    let cache = tmp.root.join("renderers");
    std::fs::create_dir_all(cache.join("mermaid/1.0.0")).unwrap();
    assert_eq!(state(&cache, &TEST), State::Pending);
    let (url, _) = cdn(b"one");
    let results = update_ticked_with(&cache, &url, &[&TEST]);
    assert_eq!(results.len(), 1);
    assert!(results[0].1.is_ok(), "{results:?}");
    assert_eq!(state(&cache, &TEST), State::Ready);
    assert!(!cache.join("mermaid/1.0.0").exists());
}

#[test]
fn update_keeps_a_held_old_version() {
    let tmp = common::Temp::new();
    let cache = tmp.root.join("renderers");
    std::fs::create_dir_all(cache.join("mermaid/1.0.0")).unwrap();
    let held = hold(&cache, &OLD).expect("the old version is held");
    let (url, _) = cdn(b"one");
    update_ticked_with(&cache, &url, &[&TEST]);
    assert_eq!(state(&cache, &TEST), State::Ready);
    assert!(cache.join("mermaid/1.0.0").is_dir());
    drop(held);
}

#[test]
fn update_leaves_unticked_renderers_alone() {
    let tmp = common::Temp::new();
    let cache = tmp.root.join("renderers");
    let (url, asked) = cdn(b"one");
    let results = update_ticked_with(&cache, &url, &[&TEST]);
    assert!(results.is_empty(), "{results:?}");
    assert_eq!(state(&cache, &TEST), State::Off);
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn a_failed_update_is_remembered() {
    let tmp = common::Temp::new();
    let cache = tmp.root.join("renderers");
    std::fs::create_dir_all(cache.join("mermaid/1.0.0")).unwrap();
    let results = update_ticked_with(&cache, UNREACHABLE, &[&TEST]);
    assert!(results[0].1.is_err());
    assert_eq!(state(&cache, &TEST), State::Pending);
    assert!(last_error(&cache, Kind::Mermaid).is_some());
    let (url, _) = cdn(b"one");
    install(&cache, &TEST, &url, &mut |_| {}).unwrap();
    assert_eq!(last_error(&cache, Kind::Mermaid), None);
}

#[test]
fn diagrams_install_reports_a_failure() {
    let tmp = common::Temp::new();
    let out = peek_command()
        .args(["diagrams", "--install", "mermaid"])
        .env("XDG_CACHE_HOME", &tmp.root)
        .env("PEEK_RENDERERS_CDN", UNREACHABLE)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Mermaid"), "{stderr}");
    let cache = tmp.root.join("peek/renderers");
    assert_eq!(state(&cache, renderer(Kind::Mermaid)), State::Off);
}

#[test]
fn diagrams_rejects_an_unknown_name() {
    let tmp = common::Temp::new();
    let out = peek_command()
        .args(["diagrams", "--install", "plantuml"])
        .env("XDG_CACHE_HOME", &tmp.root)
        .env("PEEK_RENDERERS_CDN", UNREACHABLE)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Usage"));
}
