//! The file of a view. Windows keeps temporary files in memory as long as there is room, and takes this one away by
//! itself when the game ends, even by a crash.
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Result};
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DeviceIoControl(
        file: *mut c_void,
        what: u32,
        from: *const c_void,
        from_size: u32,
        to: *mut c_void,
        to_size: u32,
        got: *mut u32,
        later: *mut c_void,
    ) -> i32;
}

pub fn memory() -> PathBuf {
    std::env::temp_dir()
}

pub fn create(path: &Path) -> Result<File> {
    const TEMPORARY: u32 = 0x100;
    const GOES_WITH_US: u32 = 0x0400_0000;
    const SET_SPARSE: u32 = 0x0009_00c4;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .attributes(TEMPORARY)
        .custom_flags(GOES_WITH_US)
        .open(path)?;
    // Without this, a write to the last place first fills all before it with zeros. If the disk can't, it still works.
    let mut got = 0;
    let none = std::ptr::null_mut();
    // SAFETY: this request has neither input nor output, and the handle is open.
    unsafe { DeviceIoControl(file.as_raw_handle(), SET_SPARSE, none, 0, none, 0, &mut got, none) };
    Ok(file)
}

pub fn read(file: &File, mut bytes: &mut [u8], mut at: u64) -> Result<()> {
    while !bytes.is_empty() {
        match file.seek_read(bytes, at) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                bytes = &mut bytes[n..];
                at += n as u64;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub fn write(file: &File, mut bytes: &[u8], mut at: u64) -> Result<()> {
    while !bytes.is_empty() {
        match file.seek_write(bytes, at) {
            Ok(0) => return Err(Error::from(ErrorKind::WriteZero)),
            Ok(n) => {
                bytes = &bytes[n..];
                at += n as u64;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Windows has done it already.
pub fn forget_dead(_: &Path) {}
