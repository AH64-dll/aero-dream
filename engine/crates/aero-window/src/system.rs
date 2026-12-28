//! What this crate asks of the system: libraries that are there or not, and on Linux files of devices.
use std::ffi::{c_char, CStr, CString};

#[cfg_attr(unix, path = "system_linux.rs")]
#[cfg_attr(windows, path = "system_windows.rs")]
mod own;
#[cfg(unix)]
pub use own::{close, is_ready, take_shared};
pub use own::{say, Library};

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
