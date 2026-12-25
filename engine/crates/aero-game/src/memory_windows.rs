//! A mapping without a file, whose handle the started game inherits. It is only reserved at first: Windows counts
//! usable memory against its limit even if nobody touches it, and half a gigabyte per game is too much for that.
use std::ffi::c_void;
use std::io::{Error, Result};
use std::ptr::NonNull;

#[repr(C)]
struct Security {
    size: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileMappingW(
        file: isize, security: *const Security, protect: u32, high: u32, low: u32, name: *const u16,
    ) -> *mut c_void;
    fn MapViewOfFile(mapping: *mut c_void, access: u32, high: u32, low: u32, size: usize) -> *mut c_void;
    fn UnmapViewOfFile(at: *const c_void) -> i32;
    fn VirtualAlloc(at: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

const READ_WRITE: u32 = 0x04;

pub struct Shared {
    at: NonNull<u8>,
    mapping: *mut c_void,
}

impl Shared {
    pub fn new(size: usize) -> Result<Self> {
        const RESERVE: u32 = 0x0400_0000;
        let security =
            Security { size: std::mem::size_of::<Security>() as u32, descriptor: std::ptr::null_mut(), inherit: 1 };
        let (high, low) = ((size as u64 >> 32) as u32, size as u32);
        let mapping =
            unsafe { CreateFileMappingW(-1, &security, READ_WRITE | RESERVE, high, low, std::ptr::null()) };
        if mapping.is_null() {
            return Err(Error::last_os_error());
        }
        Self::open(mapping as usize, size)
    }

    /// Takes over the handle, also one that was inherited.
    pub fn open(handle: usize, size: usize) -> Result<Self> {
        const ALL: u32 = 0x2 | 0x4;
        let mapping = handle as *mut c_void;
        let at = unsafe { MapViewOfFile(mapping, ALL, 0, 0, size) };
        match NonNull::new(at.cast()) {
            Some(at) => Ok(Self { at, mapping }),
            None => Err(Error::last_os_error()),
        }
    }

    pub fn at(&self) -> NonNull<u8> {
        self.at
    }

    pub fn handle(&self) -> usize {
        self.mapping as usize
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.at.as_ptr().cast());
            CloseHandle(self.mapping);
        }
    }
}

/// Doing it twice does no harm, and fresh pages are zero.
pub unsafe fn make_usable(at: *mut u8, size: usize) -> Result<()> {
    const COMMIT: u32 = 0x1000;
    let done = unsafe { VirtualAlloc(at.cast(), size, COMMIT, READ_WRITE) };
    if done.is_null() { Err(Error::last_os_error()) } else { Ok(()) }
}
