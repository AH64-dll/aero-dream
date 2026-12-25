//! An anonymous mapping, shared with every fork. Only touched pages take up real memory.
use std::ffi::c_void;
use std::io::{Error, Result};
use std::ptr::NonNull;

unsafe extern "C" {
    fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> i32;
}

pub struct Shared(NonNull<u8>, usize);

impl Shared {
    pub fn new(size: usize) -> Result<Self> {
        const READ_WRITE: i32 = 3;
        const SHARED_ANONYMOUS: i32 = 1 | 0x20;
        let raw = unsafe { mmap(std::ptr::null_mut(), size, READ_WRITE, SHARED_ANONYMOUS, -1, 0) };
        if raw as isize == -1 {
            return Err(Error::last_os_error());
        }
        Ok(Self(NonNull::new(raw.cast()).ok_or_else(|| Error::other("null rescue mapping"))?, size))
    }

    pub fn at(&self) -> NonNull<u8> {
        self.0
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // This process's final owner releases exactly the mapping allocated in new.
        unsafe { munmap(self.0.as_ptr().cast(), self.1) };
    }
}

/// The system does it when a page is touched.
pub unsafe fn make_usable(_at: *mut u8, _size: usize) -> Result<()> {
    Ok(())
}
