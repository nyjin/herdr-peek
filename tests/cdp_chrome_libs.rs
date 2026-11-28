//! A downloaded `chrome-headless-shell` that cannot start for want of shared libraries (`ldd` names them) is kept in
//! the cache, so installing them is enough: it is checked again at the next start, not downloaded again. A file of its
//! own: it puts a fake `ldd` first on this process's `PATH`.
mod common;

use common::server;
use peek::cdp::chrome::{ensure, missing_in};

#[test]
fn a_shell_missing_only_libraries_is_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    common::exe(&bin, "ldd", "printf '\\tlibnss3.so => not found\\n\\tlibc.so.6 => /lib/libc.so.6 (0x1)\\n'\n");
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    // SAFETY of the test: no other test runs in this binary, so nothing reads the environment meanwhile
    std::env::set_var("PATH", path);
    let cache = tmp.path().join("chrome");
    // the shell's loader fails, as one without its libraries does
    let (feed_url, asked) = server("7.0.0.1", common::shell_zip("exit 127\n"), false);
    let e = ensure(&cache, &feed_url, &mut |_| {}).unwrap_err();
    assert_eq!(missing_in(&e), Some(["libnss3.so".to_string()].as_slice()), "{e}");
    // kept in place: the next start finds it, nothing is downloaded again
    let exe = ensure(&cache, &feed_url, &mut |_| {}).expect("the kept shell");
    assert!(exe.starts_with(cache.join("7.0.0.1")), "{}", exe.display());
    assert_eq!(asked.lock().unwrap().iter().filter(|p| p.ends_with("shell.zip")).count(), 1);
}
