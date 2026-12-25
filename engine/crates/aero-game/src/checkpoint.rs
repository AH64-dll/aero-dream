//! Linux anonymous memory file inherited from the supervisor. Only the game writes.
//! The supervisor reads after waitpid, so it never observes a live writer.
use std::fs::File;
use std::io::{Error, Result};
use std::os::fd::FromRawFd;
use std::os::unix::fs::FileExt;

unsafe extern "C" {
    fn memfd_create(name: *const std::ffi::c_char, flags: u32) -> i32;
}

const MAX: u64 = 256 * 1024 * 1024;

pub(crate) struct Checkpoint(File);

impl Checkpoint {
    pub fn new() -> Result<Self> {
        // MFD_CLOEXEC. The descriptor stays open across fork, but not exec.
        let fd = unsafe { memfd_create(b"aero-rescue\0".as_ptr().cast(), 1) };
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        // The successful call transfers ownership of this fresh descriptor.
        Ok(Self(unsafe { File::from_raw_fd(fd) }))
    }

    fn active(&self) -> Result<u8> {
        let mut tag = [0];
        self.0.read_at(&mut tag, 0)?;
        match tag[0] {
            0..=2 => Ok(tag[0]),
            _ => Err(Error::other("invalid checkpoint tag")),
        }
    }

    fn offset(slot: u8) -> u64 {
        1 + (slot as u64 - 1) * (MAX + 8)
    }

    /// Publish with a single byte only after the entire inactive slot is valid.
    pub fn publish(&self, bytes: &[u8]) -> Result<()> {
        let len = bytes.len() as u64;
        if len == 0 || len > MAX {
            return Err(Error::other("invalid checkpoint size"));
        }
        let next = if self.active()? == 1 { 2 } else { 1 };
        let at = Self::offset(next);
        self.0.write_all_at(bytes, at + 8)?;
        self.0.write_all_at(&len.to_le_bytes(), at)?;
        self.0.write_all_at(&[next], 0)
    }

    pub fn latest(&self) -> Result<Vec<u8>> {
        let slot = self.active()?;
        if slot == 0 {
            return Err(Error::other("no checkpoint yet"));
        }
        let at = Self::offset(slot);
        let mut size = [0; 8];
        self.0.read_exact_at(&mut size, at)?;
        let len = u64::from_le_bytes(size);
        if len == 0 || len > MAX {
            return Err(Error::other("bad checkpoint length"));
        }
        let mut bytes = vec![0; len as usize];
        self.0.read_exact_at(&mut bytes, at + 8)?;
        Ok(bytes)
    }
}

#[test]
fn partial_write_keeps_last_published_slot() {
    let data = Checkpoint::new().unwrap();
    assert!(data.latest().is_err());
    data.publish(b"first").unwrap();
    data.publish(b"second").unwrap();
    data.0.write_all_at(b"broken", Checkpoint::offset(1) + 8).unwrap();
    assert_eq!(data.latest().unwrap(), b"second");
    data.publish(b"ok").unwrap();
    assert_eq!(data.latest().unwrap(), b"ok");
}
