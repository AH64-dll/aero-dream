//! Linux: shared objects, and files that stand for devices.
use super::c_text;
use std::ffi::{c_char, c_int, c_void};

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

/// In a box of its own, for whoever starts a game from a menu. Without a desktop only the terminal and the report tell it.
pub fn say(title: &str, text: &str) {
    const WARNING: u32 = 0x20;
    let Ok(at) = Library::open(crate::sdl::LIBRARY).and_then(|sdl| sdl.find("SDL_ShowSimpleMessageBox")) else { return };
    let (Ok(title), Ok(text)) = (c_text(&title.replace('\0', " ")), c_text(&text.replace('\0', " "))) else { return };
    // Sound because SDL's header gives this name that type.
    let show = unsafe { std::mem::transmute::<*mut c_void, extern "C" fn(u32, *const c_char, *const c_char, *mut c_void) -> c_int>(at) };
    show(WARNING, title.as_ptr(), text.as_ptr(), std::ptr::null_mut());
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
