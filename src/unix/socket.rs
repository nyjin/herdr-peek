//! The herdr server check: whether its socket still takes a connection.
use std::os::unix::net::UnixStream;
use std::path::Path;

pub fn answers(socket: &Path) -> bool {
    UnixStream::connect(socket).is_ok()
}
