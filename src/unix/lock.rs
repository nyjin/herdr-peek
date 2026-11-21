//! Locks between peek processes: `SourceLock`, an `O_EXCL` file that serialises one source pane's check-and-open,
//! and `try_lock`, an exclusive `flock` (one select-to-open watcher per herdr server).
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// How long a click waits for another click on the same pane to finish opening the viewer.
const LOCK_WAIT: Duration = Duration::from_secs(10);
/// A lock this old was left by a killed process.
const LOCK_STALE: Duration = Duration::from_secs(15);

/// An `O_EXCL` file at its path that serialises check-and-open; removed when dropped. Waits up to `LOCK_WAIT`, then
/// goes on without it rather than lose the click.
pub struct SourceLock(Option<PathBuf>);

impl SourceLock {
    pub fn take(path: &Path) -> SourceLock {
        SourceLock::take_within(path, LOCK_WAIT, LOCK_STALE)
    }

    /// `take` with its limits: wait up to `wait`; a lock file older than `stale` is removed and taken.
    pub fn take_within(path: &Path, wait: Duration, stale: Duration) -> SourceLock {
        let deadline = Instant::now() + wait;
        loop {
            match OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(_) => return SourceLock(Some(path.to_path_buf())),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    let age = fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
                    if age.is_some_and(|a| a > stale) {
                        let _ = fs::remove_file(path);
                        continue;
                    }
                }
                Err(_) => return SourceLock(None),
            }
            if Instant::now() > deadline {
                return SourceLock(None);
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Whether the lock was taken (or the caller went on without it).
    pub fn held(&self) -> bool {
        self.0.is_some()
    }
}

impl Drop for SourceLock {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

/// An exclusive `flock` on `path`, held while the returned file is open; `None` when another process holds it.
pub fn try_lock(path: &Path) -> io::Result<Option<File>> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    // SAFETY: flock(2) on a descriptor this function owns; no pointers.
    let held = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
    Ok(held.then_some(file))
}
