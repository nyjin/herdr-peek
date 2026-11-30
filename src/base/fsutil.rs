//! Files and folders: atomic writes, private (0700) folders, and a folder's lock.
use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

/// Writes through a temp file in the same folder and renames it over `path`, so a reader never sees half a file.
/// Missing folders are created with the default mode.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.{n}.tmp", std::process::id()));
    fs::write(&tmp, bytes).and_then(|()| fs::rename(&tmp, path)).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Creates `dir` 0700 or checks the one there: a real folder (not a link), owned by `uid`, tightened to 0700. For
/// folders in a place other users can write to (`/tmp`); the parent must exist.
#[cfg(unix)]
pub fn private_dir(dir: &Path, uid: u32) -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = fs::symlink_metadata(dir)?;
    if !meta.file_type().is_dir() {
        let what = if meta.file_type().is_symlink() { "a link" } else { "not a folder" };
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is {what}", dir.display())));
    }
    if meta.uid() != uid {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is not ours", dir.display())));
    }
    if meta.mode() & 0o777 != 0o700 {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Creates `path` and the folders missing above it 0700, and sets `path` itself to 0700 when it was already there
/// (an older peek made the cache folder with the default mode). For private content under the home folder.
#[cfg(unix)]
pub fn private_dir_all(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

/// `dir` (created) locked through its `.lock` file until the returned file is dropped: one process at a time
/// downloads into or prunes a cache folder.
pub fn lock_folder(dir: &Path) -> io::Result<File> {
    lock_folder_saying(dir, &mut || {})
}

/// `lock_folder`, calling `waiting` first when another process holds the lock (it is downloading).
pub fn lock_folder_saying(dir: &Path, waiting: &mut dyn FnMut()) -> io::Result<File> {
    fs::create_dir_all(dir)?;
    let file = File::create(dir.join(".lock"))?;
    match file.try_lock() {
        Ok(()) => return Ok(file),
        Err(fs::TryLockError::WouldBlock) => waiting(),
        Err(fs::TryLockError::Error(e)) => return Err(e),
    }
    file.lock()?;
    Ok(file)
}
