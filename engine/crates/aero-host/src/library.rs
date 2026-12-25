//! The few system functions that load a script's code.
use crate::Result;
use std::ffi::{c_char, c_void, CString};

/// It is never unloaded: old code is small, and something might still point into it.
#[derive(Clone, Copy)]
pub struct Library(*mut c_void);

impl Library {
    /// The system never loads one path twice, so every build needs its own name.
    pub fn open(path: &str) -> Result<Self> {
        let library = load(path)?;
        if library.is_null() { Err(last_error()) } else { Ok(Self(library)) }
    }

    pub fn find(&self, name: &str) -> Result<*mut c_void> {
        let word = CString::new(name).map_err(|_| "bad name".to_string())?;
        #[cfg(unix)]
        let at = unsafe { dlsym(self.0, word.as_ptr()) };
        #[cfg(windows)]
        let at = unsafe { GetProcAddress(self.0, word.as_ptr()) };
        if at.is_null() { Err(format!("this isn't a script module: it has no {name}")) } else { Ok(at) }
    }
}

const ZERO: &str = "a path can't have a zero byte";

#[cfg(unix)]
unsafe extern "C" {
    fn dlopen(path: *const c_char, flags: std::ffi::c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

#[cfg(unix)]
fn load(path: &str) -> Result<*mut c_void> {
    const RTLD_NOW: std::ffi::c_int = 2;
    let name = CString::new(path).map_err(|_| ZERO.to_string())?;
    Ok(unsafe { dlopen(name.as_ptr(), RTLD_NOW) })
}

#[cfg(unix)]
fn last_error() -> String {
    let why = unsafe { dlerror() };
    if why.is_null() {
        return "can't load the module".into();
    }
    unsafe { std::ffi::CStr::from_ptr(why) }.to_string_lossy().to_string()
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(path: *const u16) -> *mut c_void;
    fn GetProcAddress(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// In UTF-16, since a folder may have a name in any language. Windows wants backslashes here.
#[cfg(windows)]
fn load(path: &str) -> Result<*mut c_void> {
    if path.contains('\0') {
        return Err(ZERO.into());
    }
    let wide: Vec<u16> = path.replace('/', "\\").encode_utf16().chain([0]).collect();
    Ok(unsafe { LoadLibraryW(wide.as_ptr()) })
}

#[cfg(windows)]
fn last_error() -> String {
    format!("can't load the module: {}", std::io::Error::last_os_error())
}
