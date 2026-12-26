//! What this crate asks of the system: libraries that are there or not, and files of devices.
use std::ffi::{c_char, c_int, c_void, CStr, CString};

unsafe extern "C" {
    fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn poll(files: *mut Poll, count: u64, ms: c_int) -> c_int;
    fn mmap(at: *mut c_void, size: usize, access: c_int, how: c_int, file: c_int, from: i64) -> *mut c_void;
    fn munmap(at: *mut c_void, size: usize) -> c_int;
    pub fn close(file: c_int) -> c_int;
}

#[repr(C)]
struct Poll {
    file: c_int,
    wanted: i16,
    got: i16,
}

/// Whether there is something to read.
pub fn is_ready(file: c_int, ms: c_int) -> bool {
    let mut one = Poll { file, wanted: 1, got: 0 };
    unsafe { poll(&mut one, 1, ms) > 0 }
}

/// A copy of what another program put into shared memory, without its last zero byte. Closes the file.
pub fn take_shared(file: c_int, size: usize) -> Option<Vec<u8>> {
    const READ: c_int = 1;
    const PRIVATE: c_int = 2;
    unsafe {
        let at = if (1..1 << 24).contains(&size) { mmap(std::ptr::null_mut(), size, READ, PRIVATE, file, 0) } else { std::ptr::null_mut() };
        close(file);
        if at.is_null() || at as isize == -1 {
            return None;
        }
        let mut bytes = std::slice::from_raw_parts(at as *const u8, size).to_vec();
        munmap(at, size);
        while bytes.last() == Some(&0) {
            bytes.pop();
        }
        Some(bytes)
    }
}

/// Never unloaded: a driver may use the same one.
#[derive(Clone, Copy)]
pub struct Library(*mut c_void);

impl Library {
    pub fn open(name: &str) -> Result<Library, String> {
        let word = c_text(name)?;
        const NOW: c_int = 2;
        let library = unsafe { dlopen(word.as_ptr(), NOW) };
        if library.is_null() { Err(format!("{name} isn't there")) } else { Ok(Library(library)) }
    }

    pub fn find(&self, name: &str) -> Result<*mut c_void, String> {
        let word = c_text(name)?;
        let at = unsafe { dlsym(self.0, word.as_ptr()) };
        if at.is_null() { Err(format!("a library of the desktop has no {name}")) } else { Ok(at) }
    }
}

pub fn c_text(text: &str) -> Result<CString, String> {
    CString::new(text).map_err(|_| "a text for the desktop has a zero byte".to_string())
}

/// # Safety
/// `at` is null or points to bytes that end in 0.
pub unsafe fn text(at: *const c_char) -> String {
    if at.is_null() { String::new() } else { unsafe { CStr::from_ptr(at) }.to_string_lossy().to_string() }
}

/// Declares a table of C functions that are looked up in a library when the program runs.
macro_rules! functions {
    ($table:ident { $($name:ident($($arg:ty),*) $(-> $back:ty)?;)* }) => {
        #[allow(non_snake_case)]
        #[derive(Clone, Copy)]
        struct $table {
            $($name: extern "C" fn($($arg),*) $(-> $back)?,)*
        }

        impl $table {
            fn load(library: &crate::system::Library) -> Result<$table, String> {
                Ok($table {
                    // Sound as far as the types above are those of the library's documentation.
                    $($name: unsafe { std::mem::transmute::<*mut std::ffi::c_void, extern "C" fn($($arg),*) $(-> $back)?>(library.find(stringify!($name))?) },)*
                })
            }
        }
    };
}
pub(crate) use functions;
