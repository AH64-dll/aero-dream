//! Windows: libraries that are found beside the program.
use super::c_text;
use std::ffi::{c_char, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(owner: *mut c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
}

/// Asks nothing of SDL, which may be what is missing.
pub fn say(title: &str, text: &str) {
    const WITH_A_SIGN: u32 = 0x30;
    const IN_FRONT: u32 = 0x1_0000;
    let wide = |text: &str| text.replace('\0', " ").encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide(title));
    // Both end with a zero and live until the message is closed.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), WITH_A_SIGN | IN_FRONT) };
}

/// Never unloaded: a driver may use the same one.
#[derive(Clone, Copy)]
pub struct Library(*mut c_void);

impl Library {
    /// The one beside the program or in a folder above it, as in `engine/` for `engine/target/release`. Else Windows
    /// looks, among other places in PATH.
    pub fn open(name: &str) -> Result<Library, String> {
        let load = |path: &Path| {
            let word: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            // The name ends with a zero, and a library's own start code may run on any thread.
            unsafe { LoadLibraryW(word.as_ptr()) }
        };
        let own = std::env::current_exe().unwrap_or_default();
        let near = own.ancestors().skip(1).take(4).map(|folder| folder.join(name)).filter(|file| file.is_file());
        let library = near.map(|file| load(&file)).find(|l| !l.is_null()).unwrap_or_else(|| load(name.as_ref()));
        if library.is_null() { Err(format!("{name} isn't there. Put it beside the program")) } else { Ok(Library(library)) }
    }

    pub fn find(&self, name: &str) -> Result<*mut c_void, String> {
        let word = c_text(name)?;
        let at = unsafe { GetProcAddress(self.0, word.as_ptr()) };
        if at.is_null() { Err(format!("a library of the desktop has no {name}")) } else { Ok(at) }
    }
}
