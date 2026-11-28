//! POSIX shared memory for tile images (`ImageTransport`): a buffer is made under `/pk<pid>_<n>`, filled (drawn as RGBA,
//! stored as RGB), and handed to the terminal by name (`ansi::transmit_shm`), which reads and unlinks it.
use crate::base::platform::{ImageTransport, Payload};
use std::cell::Cell;
use std::ffi::CString;
use std::io;

/// Names its objects `/pk<pid>_<n>`, `n` counting from 1. Main thread only.
#[derive(Default)]
pub struct ShmTransport {
    made: Cell<u64>,
}

impl ShmTransport {
    pub fn new() -> ShmTransport {
        ShmTransport::default()
    }
}

impl ImageTransport for ShmTransport {
    fn stash(&self, w: u32, h: u32, fill: &mut dyn FnMut(&mut [u8])) -> Result<Payload, String> {
        self.made.set(self.made.get() + 1);
        let name = format!("/pk{}_{}", std::process::id(), self.made.get());
        let (pixels, len) = (w as usize * h as usize, w as usize * h as usize * 3);
        let c = CString::new(name.as_str()).map_err(|e| e.to_string())?;
        // SAFETY: a new object of `len` bytes, mapped, filled through a slice of exactly that length, and unmapped;
        // the descriptor is closed once mapped, and the object unlinked when it could not be mapped.
        unsafe {
            let fd = libc::shm_open(c.as_ptr(), libc::O_CREAT | libc::O_RDWR | libc::O_EXCL, 0o600);
            if fd < 0 {
                return Err(format!("shm_open {name}: {}", io::Error::last_os_error()));
            }
            let ok = libc::ftruncate(fd, len as libc::off_t) == 0;
            let p = if ok {
                libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0)
            } else {
                libc::MAP_FAILED
            };
            libc::close(fd);
            if p == libc::MAP_FAILED {
                libc::shm_unlink(c.as_ptr());
                return Err(format!("mapping {name} failed"));
            }
            let mut rgba = vec![0u8; pixels * 4];
            fill(&mut rgba);
            let out = std::slice::from_raw_parts_mut(p as *mut u8, len);
            for (to, from) in out.chunks_exact_mut(3).zip(rgba.chunks_exact(4)) {
                to.copy_from_slice(&from[..3]);
            }
            libc::munmap(p, len);
        }
        Ok(Payload::Shm { name, w, h })
    }

    fn discard(&self, payload: &Payload) {
        if let Payload::Shm { name, .. } = payload {
            if let Ok(c) = CString::new(name.as_str()) {
                // SAFETY: unlinks a name; no memory is touched.
                unsafe { libc::shm_unlink(c.as_ptr()) };
            }
        }
    }
}
