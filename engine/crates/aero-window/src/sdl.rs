//! Desktops without Wayland, and Windows, through SDL2. On Linux it is only used if it is installed.
use crate::system::{c_text, functions, text, Library};
use crate::{Event, Key};
use std::ffi::{c_char, c_void};
use std::ptr::null;

const INIT_VIDEO: u32 = 0x20;
const CENTERED: i32 = 0x2fff_0000;
const WINDOW_RESIZABLE: u32 = 0x20;
const WINDOW_VULKAN: u32 = 0x1000_0000;
const WINDOW_HIGH_DPI: u32 = 0x2000;
const FULLSCREEN_DESKTOP: u32 = 0x1001;
/// The kind of events about the window itself.
const WINDOW: u32 = 0x200;

/// `SDL_Event`, a union of 56 bytes, as words.
#[repr(C)]
#[derive(Clone, Copy)]
struct RawEvent {
    words: [u64; 8],
}

functions! { Sdl {
    SDL_InitSubSystem(u32) -> i32;
    SDL_QuitSubSystem(u32);
    SDL_GetError() -> *const c_char;
    SDL_SetHint(*const c_char, *const c_char) -> i32;
    SDL_CreateWindow(*const c_char, i32, i32, i32, i32, u32) -> *mut c_void;
    SDL_DestroyWindow(*mut c_void);
    SDL_SetWindowTitle(*mut c_void, *const c_char);
    SDL_SetWindowFullscreen(*mut c_void, u32) -> i32;
    SDL_GetWindowSize(*mut c_void, *mut i32, *mut i32);
    SDL_Vulkan_GetDrawableSize(*mut c_void, *mut i32, *mut i32);
    SDL_Vulkan_GetInstanceExtensions(*mut c_void, *mut u32, *mut *const c_char) -> i32;
    SDL_Vulkan_CreateSurface(*mut c_void, *mut c_void, *mut u64) -> i32;
    SDL_PollEvent(*mut RawEvent) -> i32;
    SDL_SetRelativeMouseMode(i32) -> i32;
    SDL_StartTextInput();
    SDL_StopTextInput();
} }

/// Its name on this system, and what it should do there.
#[cfg(unix)]
pub(crate) const LIBRARY: &str = "libSDL2-2.0.so.0";
#[cfg(unix)]
const HINTS: [(&str, &str); 2] = [("SDL_VIDEODRIVER", "x11,wayland"), ("SDL_VIDEO_HIGHDPI_DISABLED", "0")];
#[cfg(windows)]
pub(crate) const LIBRARY: &str = "SDL2.dll";
/// With scaling, a window's size is in points on every display, as it is on Linux.
#[cfg(windows)]
const HINTS: [(&str, &str); 2] = [("SDL_WINDOWS_DPI_AWARENESS", "permonitorv2"), ("SDL_WINDOWS_DPI_SCALING", "1")];

pub struct Other {
    sdl: Sdl,
    handle: *mut c_void,
    is_seen: bool,
}

impl Other {
    pub fn open(title: &str, size: [u32; 2]) -> Result<Other, String> {
        let sdl = Sdl::load(&Library::open(LIBRARY)?)?;
        for (name, value) in HINTS {
            let (name, value) = (c_text(name)?, c_text(value)?);
            (sdl.SDL_SetHint)(name.as_ptr(), value.as_ptr());
        }
        if (sdl.SDL_InitSubSystem)(INIT_VIDEO) != 0 {
            return Err(error(&sdl, "connecting to the desktop"));
        }
        let title = c_text(title)?;
        let flags = WINDOW_VULKAN | WINDOW_RESIZABLE | WINDOW_HIGH_DPI;
        let [w, h] = size.map(|n| n as i32);
        let handle = (sdl.SDL_CreateWindow)(title.as_ptr(), CENTERED, CENTERED, w, h, flags);
        if handle.is_null() {
            let why = error(&sdl, "opening a window");
            (sdl.SDL_QuitSubSystem)(INIT_VIDEO);
            return Err(why);
        }
        Ok(Other { sdl, handle, is_seen: true })
    }

    pub fn extensions(&self) -> Result<Vec<String>, String> {
        let mut names: [*const c_char; 16] = [null(); 16];
        let mut count = 16u32;
        if (self.sdl.SDL_Vulkan_GetInstanceExtensions)(self.handle, &mut count, names.as_mut_ptr()) == 0 {
            return Err(error(&self.sdl, "asking what the window needs"));
        }
        Ok(names[..(count as usize).min(16)].iter().map(|n| unsafe { text(*n) }).collect())
    }

    pub fn surface(&self, instance: *mut c_void) -> Result<u64, String> {
        let mut surface = 0;
        match (self.sdl.SDL_Vulkan_CreateSurface)(self.handle, instance, &mut surface) {
            0 => Err(error(&self.sdl, "connecting Vulkan to the window")),
            _ => Ok(surface),
        }
    }

    pub fn poll(&mut self, events: &mut Vec<Event>) {
        let mut raw = RawEvent { words: [0; 8] };
        while (self.sdl.SDL_PollEvent)(&mut raw) != 0 {
            if raw.kind() == WINDOW {
                match raw.u8(12) {
                    // Hidden and minimized, or shown and back again.
                    2 | 7 => self.is_seen = false,
                    1 | 3 | 8 | 9 => self.is_seen = true,
                    _ => {}
                }
            }
            events.extend(raw.decode());
        }
    }

    pub fn is_seen(&self) -> bool {
        self.is_seen
    }

    fn size(&self, ask: extern "C" fn(*mut c_void, *mut i32, *mut i32)) -> [u32; 2] {
        let (mut w, mut h) = (0, 0);
        ask(self.handle, &mut w, &mut h);
        [w.max(0) as u32, h.max(0) as u32]
    }

    pub fn pixels(&self) -> [u32; 2] {
        self.size(self.sdl.SDL_Vulkan_GetDrawableSize)
    }

    pub fn points(&self) -> [u32; 2] {
        self.size(self.sdl.SDL_GetWindowSize)
    }

    pub fn set_title(&mut self, title: &str) {
        if let Ok(title) = c_text(title) {
            (self.sdl.SDL_SetWindowTitle)(self.handle, title.as_ptr());
        }
    }

    pub fn set_fullscreen(&mut self, on: bool) {
        (self.sdl.SDL_SetWindowFullscreen)(self.handle, if on { FULLSCREEN_DESKTOP } else { 0 });
    }

    pub fn capture_mouse(&mut self, on: bool) {
        (self.sdl.SDL_SetRelativeMouseMode)(on as i32);
    }

    pub fn set_typing(&mut self, on: bool) {
        if on { (self.sdl.SDL_StartTextInput)() } else { (self.sdl.SDL_StopTextInput)() }
    }
}

impl Drop for Other {
    fn drop(&mut self) {
        (self.sdl.SDL_DestroyWindow)(self.handle);
        (self.sdl.SDL_QuitSubSystem)(INIT_VIDEO);
    }
}

/// With SDL's text for the last error on this thread.
fn error(sdl: &Sdl, what: &str) -> String {
    format!("{what}: {}", unsafe { text((sdl.SDL_GetError)()) })
}

impl RawEvent {
    fn u32(&self, at: usize) -> u32 {
        (self.words[at / 8] >> (at % 8 * 8)) as u32
    }
    fn i32(&self, at: usize) -> i32 {
        self.u32(at) as i32
    }
    fn u8(&self, at: usize) -> u8 {
        self.u32(at) as u8
    }
    fn f32(&self, at: usize) -> f32 {
        f32::from_bits(self.u32(at))
    }
    fn kind(&self) -> u32 {
        self.u32(0)
    }

    /// Nothing for events that don't matter to a game.
    fn decode(&self) -> Option<Event> {
        Some(match self.kind() {
            0x100 => Event::Close,
            WINDOW => match self.u8(12) {
                5 | 6 => Event::Resized,
                12 => Event::Focus(true),
                13 => Event::Focus(false),
                14 => Event::Close,
                _ => return None,
            },
            0x300 | 0x301 => {
                Event::Key { key: Key::from_code(self.u32(16))?, down: self.u8(12) == 1, repeat: self.u8(13) != 0 }
            }
            0x303 => {
                let bytes: Vec<u8> = (12..44).map(|i| self.u8(i)).take_while(|b| *b != 0).collect();
                Event::Text(String::from_utf8_lossy(&bytes).to_string())
            }
            0x400 => Event::Mouse {
                x: self.i32(20) as f32,
                y: self.i32(24) as f32,
                dx: self.i32(28) as f32,
                dy: self.i32(32) as f32,
            },
            0x401 | 0x402 => Event::MouseButton {
                button: self.u8(16).wrapping_sub(1),
                down: self.u8(17) == 1,
                x: self.i32(20) as f32,
                y: self.i32(24) as f32,
            },
            0x403 => Event::Wheel { x: self.f32(28), y: self.f32(32) },
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(fields: &[(usize, u32)]) -> RawEvent {
        let mut words = [0u64; 8];
        for (at, value) in fields {
            words[at / 8] |= (*value as u64) << (at % 8 * 8);
        }
        RawEvent { words }
    }

    #[test]
    fn decodes() {
        let key = raw(&[(0, 0x300), (12, 1), (16, 26)]).decode();
        assert_eq!(key, Some(Event::Key { key: Key::W, down: true, repeat: false }));
        let motion = raw(&[(0, 0x400), (20, 5), (24, 6), (28, -2i32 as u32), (32, 3)]).decode();
        assert_eq!(motion, Some(Event::Mouse { x: 5.0, y: 6.0, dx: -2.0, dy: 3.0 }));
        let typed = raw(&[(0, 0x303), (12, u32::from_le_bytes([0xd8, 0xb9, 0, 0]))]).decode();
        assert_eq!(typed, Some(Event::Text("ع".into())));
        assert_eq!(raw(&[(0, 0x650), (12, 99)]).decode(), None);
    }
}
