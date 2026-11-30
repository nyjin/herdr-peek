//! `bin/peek`, the plugin's command: the checkout's build first, then the release binary kept for the plugin's
//! version, then a download of it with its SHA-256 checked. It runs in a copy of the plugin root (`bin/peek` and a
//! `herdr-plugin.toml`), with `tests/fixtures/bin_peek/` first on `PATH`: a `curl` that serves files from a folder
//! (no network), a `uname` that names the platform asked for, and `shasum` and `sha256sum` that log their call.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::io::{BufRead, BufReader};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const VERSION: &str = "1.2.3";

struct Root {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    serve: PathBuf,
    calls: PathBuf,
}

/// A copy of the plugin root at version `VERSION`, and an empty folder for the fake curl to serve.
fn root() -> Root {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("plugin");
    fs::create_dir_all(root.join("bin")).unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    fs::copy(repo.join("bin/peek"), root.join("bin/peek")).unwrap();
    let manifest = fs::read_to_string(repo.join("herdr-plugin.toml")).unwrap();
    let ours = format!("version = \"{}\"", env!("CARGO_PKG_VERSION"));
    let manifest = manifest.replacen(&ours, &format!("version = \"{VERSION}\""), 1);
    assert!(manifest.contains(&format!("version = \"{VERSION}\"")), "the manifest's version line");
    fs::write(root.join("herdr-plugin.toml"), manifest).unwrap();
    let serve = tmp.path().join("serve");
    fs::create_dir_all(&serve).unwrap();
    let calls = tmp.path().join("calls");
    Root { _tmp: tmp, root, serve, calls }
}

/// A shell script at `path` that prints `name` and its arguments.
fn program(path: &Path, name: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\necho \"{name} $*\"\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// The POSIX cksum of `bytes`, which the fake checksum tools give as the hash.
fn cksum(bytes: &[u8]) -> String {
    let mut child = Command::new("cksum")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), bytes).unwrap();
    let out = child.wait_with_output().unwrap();
    String::from_utf8(out.stdout).unwrap().split_whitespace().next().unwrap().to_string()
}

impl Root {
    /// The release for `asset` served, with a `.sha256` saying `sum` (the right one when `None`).
    fn serve(&self, asset: &str, sum: Option<&str>) {
        let binary = "#!/bin/sh\necho \"release peek $*\"\n";
        fs::write(self.serve.join(asset), binary).unwrap();
        let sum = sum.map(String::from).unwrap_or_else(|| cksum(binary.as_bytes()));
        fs::write(self.serve.join(format!("{asset}.sha256")), format!("{sum}  {asset}\n")).unwrap();
    }

    /// `bin/peek` with `args`, on a `uname` of `os` and `arch`.
    fn run(&self, os: &str, arch: &str, args: &[&str]) -> Output {
        self.command(os, arch, args).output().unwrap()
    }

    /// `bin/peek` as `run` runs it, to start.
    fn command(&self, os: &str, arch: &str, args: &[&str]) -> Command {
        let fakes = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bin_peek");
        self.command_on(&format!("{}:/usr/bin:/bin", fakes.display()), os, arch, args)
    }

    /// `run`, with `path` as the whole `PATH`.
    fn run_on(&self, path: &str, os: &str, arch: &str, args: &[&str]) -> Output {
        self.command_on(path, os, arch, args).output().unwrap()
    }

    fn command_on(&self, path: &str, os: &str, arch: &str, args: &[&str]) -> Command {
        let mut cmd = Command::new(self.root.join("bin/peek"));
        cmd.env_clear();
        // a user's shell runs under a UTF-8 locale, where macOS's /bin/sh (bash 3.2) takes the bytes of a `…` right
        // after `$name` as part of the name; Linux's /bin/sh (dash) reads bytes, and may not have the locale
        if cfg!(target_os = "macos") {
            cmd.env("LC_ALL", "en_US.UTF-8");
        }
        cmd.args(args)
            .env("PATH", path)
            .env("FAKE_SERVE", &self.serve)
            .env("FAKE_CALLS", &self.calls)
            .env("FAKE_UNAME_S", os)
            .env("FAKE_UNAME_M", arch);
        cmd
    }

    fn calls(&self) -> Vec<String> {
        fs::read_to_string(&self.calls).unwrap_or_default().lines().map(String::from).collect()
    }

    fn kept(&self) -> PathBuf {
        self.root.join(".release").join(VERSION).join("peek")
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn prefers_the_checkout_build() {
    let r = root();
    program(&r.root.join("target/release/peek"), "checkout peek");
    program(&r.kept(), "kept peek");
    let out = r.run("Darwin", "arm64", &["viewer", "a b"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "checkout peek viewer a b\n");
    assert!(r.calls().is_empty(), "nothing downloaded: {:?}", r.calls());
}

#[test]
fn uses_the_kept_release() {
    let r = root();
    program(&r.kept(), "kept peek");
    let out = r.run("Linux", "x86_64", &["watch", "--spawn"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "kept peek watch --spawn\n");
    assert!(r.calls().is_empty(), "nothing downloaded: {:?}", r.calls());
}

#[test]
fn downloads_checks_and_runs() {
    let base = "https://github.com/nyjin/herdr-peek/releases/download/v1.2.3";
    for (os, arch, asset, check) in [
        ("Darwin", "arm64", "peek-macos-aarch64", "shasum -a 256"),
        ("Linux", "x86_64", "peek-linux-x86_64", "sha256sum"),
        ("Linux", "aarch64", "peek-linux-aarch64", "sha256sum"),
    ] {
        let r = root();
        r.serve(asset, None);
        let out = r.run(os, arch, &["link"]);
        assert!(out.status.success(), "{os} {arch}: {}", stderr(&out));
        assert_eq!(stdout(&out), "release peek link\n", "{os} {arch}");
        let platform = asset.trim_start_matches("peek-");
        assert_eq!(stderr(&out), format!("peek: downloading peek {VERSION} for {platform}\u{2026}\n"), "{os} {arch}");
        let calls = r.calls();
        assert_eq!(calls[..2], [format!("curl {base}/{asset}"), format!("curl {base}/{asset}.sha256")], "{os} {arch}");
        assert!(calls[2].starts_with(&format!("{check} ")), "{os} {arch} checks with {check}: {calls:?}");
        // a network that drops packets cannot hang the run before it fails (and falls back to a kept version)
        let args = fs::read_to_string(r.calls.with_extension("args")).unwrap();
        assert!(args.lines().all(|l| l.contains("--connect-timeout 10")), "{args}");
        assert!(r.kept().is_file(), "kept for the next run");
        // the next run finds it kept
        let again = r.run(os, arch, &["link"]);
        assert_eq!(stdout(&again), "release peek link\n");
        assert_eq!(r.calls().len(), calls.len(), "no second download");
        let left: Vec<_> = fs::read_dir(r.root.join(".release")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, [VERSION], "no partial download left beside it");
    }
}

#[test]
fn refuses_a_checksum_mismatch() {
    let r = root();
    r.serve("peek-linux-x86_64", Some("0000"));
    let out = r.run("Linux", "x86_64", &["viewer"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout(&out).is_empty(), "nothing ran: {}", stdout(&out));
    let err = stderr(&out);
    assert!(err.contains("SHA-256") && err.contains("cargo build --release"), "{err}");
    let kept: Vec<_> = fs::read_dir(r.root.join(".release")).map(|d| d.collect::<Vec<_>>()).unwrap_or_default();
    assert!(kept.is_empty(), "nothing kept: {kept:?}");
}

#[test]
fn a_failed_download_keeps_nothing() {
    let r = root();
    let out = r.run("Darwin", "arm64", &["viewer"]);
    assert_eq!(out.status.code(), Some(1));
    let err = stderr(&out);
    assert!(err.contains("download") && err.contains("cargo build --release"), "{err}");
    assert!(!r.kept().exists());
}

#[test]
fn unsupported_platform_explains() {
    let r = root();
    let out = r.run("Darwin", "x86_64", &["viewer"]);
    assert_eq!(out.status.code(), Some(1));
    let err = stderr(&out);
    assert!(err.contains("Darwin x86_64") && err.contains("cargo build --release"), "{err}");
    assert!(r.calls().is_empty(), "nothing fetched: {:?}", r.calls());
}

#[test]
fn an_update_keeps_only_the_version_it_runs() {
    // The old version's watcher runs from its `.release/<version>/peek` and leaves once that binary is gone
    // (`tests/watcher.rs`); another run's download in progress (`.part-<pid>`) is left alone
    let r = root();
    program(&r.root.join(".release/1.2.2/peek"), "old peek");
    fs::create_dir_all(r.root.join(".release/.part-99999")).unwrap();
    r.serve("peek-linux-x86_64", None);
    let out = r.run("Linux", "x86_64", &["link"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "release peek link\n");
    let mut left: Vec<String> = fs::read_dir(r.root.join(".release"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, [".part-99999", VERSION], "the other version is gone");
}

#[test]
fn a_missing_checksum_tool_is_named() {
    // a PATH with the fake curl and uname and the tools the script uses, but no sha256sum
    let r = root();
    r.serve("peek-linux-x86_64", None);
    let bin = r.root.parent().unwrap().join("path");
    fs::create_dir_all(&bin).unwrap();
    let fakes = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bin_peek");
    for fake in ["curl", "uname"] {
        std::os::unix::fs::symlink(fakes.join(fake), bin.join(fake)).unwrap();
    }
    for tool in ["sed", "head", "cut", "mkdir", "dirname", "rm", "chmod", "mv", "cat", "cp"] {
        let real = ["/usr/bin", "/bin"].iter().map(|d| Path::new(d).join(tool)).find(|p| p.exists()).unwrap();
        std::os::unix::fs::symlink(real, bin.join(tool)).unwrap();
    }
    let out = r.run_on(&bin.display().to_string(), "Linux", "x86_64", &["viewer"]);
    assert_eq!(out.status.code(), Some(1));
    let err = stderr(&out);
    assert!(err.contains("no sha256sum to check the download") && err.contains("cargo build --release"), "{err}");
    assert!(r.calls().is_empty(), "nothing fetched without a way to check it: {:?}", r.calls());
}

#[test]
fn a_failed_download_runs_the_kept_older_version() {
    // the minutes between a release and its Linux assets: the version kept before still runs, with a notice, and stays
    // (it is pruned only once the new one is fetched)
    for served in [None, Some("0000")] {
        let r = root();
        program(&r.root.join(".release/1.2.2/peek"), "old peek");
        if let Some(sum) = served {
            r.serve("peek-linux-aarch64", Some(sum));
        }
        let out = r.run("Linux", "aarch64", &["link", "a b"]);
        assert!(out.status.success(), "{served:?}: {}", stderr(&out));
        assert_eq!(stdout(&out), "old peek link a b\n", "{served:?}");
        let err = stderr(&out);
        // one notice, last, after the download line (and curl's own error line, when it failed)
        let notices: Vec<&str> = err.lines().filter(|l| l.contains("running the kept peek 1.2.2 meanwhile")).collect();
        assert_eq!(notices.len(), 1, "{served:?}: {err}");
        assert_eq!(err.lines().last(), Some(notices[0]), "{served:?}: {err}");
        let left: Vec<_> = fs::read_dir(r.root.join(".release")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["1.2.2"], "{served:?}: the older one stays, nothing else is kept");
    }
}


/// `.release/.fetching`, the lock of the one run that downloads, naming that run's process `pid`.
fn fetching(r: &Root, pid: u32) {
    fs::create_dir_all(r.root.join(".release")).unwrap();
    fs::write(r.root.join(".release/.fetching"), format!("{pid}\n")).unwrap();
}

#[test]
fn a_run_waits_for_another_runs_download() {
    // One run downloads at a time: another waits for that binary rather than fetch a second one, and never replaces
    // it (a watcher may already run from it, and a replaced binary makes the watcher leave).
    let r = root();
    r.serve("peek-linux-x86_64", None);
    let mut other = Command::new("sleep").arg("30").spawn().unwrap();
    fetching(&r, other.id());
    let mut waiting = r.command("Linux", "x86_64", &["link"]);
    let mut waiting = waiting.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    // kept open until the run ends, so that a later line to stderr does not meet a closed pipe
    let mut err = BufReader::new(waiting.stderr.take().unwrap());
    let mut said = String::new();
    err.read_line(&mut said).unwrap();
    assert!(said.contains("waiting for another run's download"), "{said}");
    // the other run keeps its binary and lets go
    program(&r.kept(), "kept peek");
    fs::remove_file(r.root.join(".release/.fetching")).unwrap();
    let out = waiting.wait_with_output().unwrap();
    drop(err);
    let _ = other.kill();
    let _ = other.wait();
    assert!(out.status.success());
    assert_eq!(stdout(&out), "kept peek link\n");
    assert!(r.calls().is_empty(), "no second download: {:?}", r.calls());
}

#[test]
fn a_pane_focus_leaves_while_another_run_downloads() {
    // The hook on every pane focus does not wait for a download: the run downloading, or the next pane focus, starts
    // the watcher.
    let r = root();
    r.serve("peek-linux-x86_64", None);
    let mut other = Command::new("sleep").arg("30").spawn().unwrap();
    fetching(&r, other.id());
    let started = Instant::now();
    let out = r.run("Linux", "x86_64", &["watch", "--ensure"]);
    let took = started.elapsed();
    let _ = other.kill();
    let _ = other.wait();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).is_empty(), "nothing ran: {}", stdout(&out));
    assert!(r.calls().is_empty(), "nothing fetched: {:?}", r.calls());
    // well under the 30 s the other run holds the lock (a first run of a new script can take a second on macOS)
    assert!(took < Duration::from_secs(10), "waited {took:?}");
}

#[test]
fn a_lock_left_by_a_killed_run_is_taken_over() {
    let r = root();
    r.serve("peek-linux-x86_64", None);
    let mut gone = Command::new("true").spawn().unwrap();
    gone.wait().unwrap();
    fetching(&r, gone.id());
    let out = r.run("Linux", "x86_64", &["link"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "release peek link\n");
    let left: Vec<_> = fs::read_dir(r.root.join(".release")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, [VERSION], "the lock goes with the download");
}
