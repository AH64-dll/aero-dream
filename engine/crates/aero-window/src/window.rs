use crate::sdl::*;
use crate::Event;
use std::ffi::{c_char, c_void, CString};
use std::ptr::null;

pub struct Window {
    handle: *mut c_void,
    closed: bool,
    pads: Vec<(u32, *mut c_void)>,
    /// The display server, such as "wayland".
    pub driver: String,
}

fn c_text(text: &str) -> Result<CString, String> {
    CString::new(text).map_err(|_| "a text for the window has a zero byte".to_string())
}

impl Window {
    /// Opens at this size in points. A display that scales gives it more pixels: see `pixels`.
    pub fn open(title: &str, width: u32, height: u32) -> Result<Self, String> {
        Self::with_flags(title, width, height, 0)
    }

    /// The same, but not shown. For tests.
    pub fn hidden(title: &str, width: u32, height: u32) -> Result<Self, String> {
        Self::with_flags(title, width, height, WINDOW_HIDDEN)
    }

    fn with_flags(title: &str, width: u32, height: u32, more: u32) -> Result<Self, String> {
        if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) {
            return Err(format!("a window can't be {width}x{height}"));
        }
        unsafe {
            #[cfg(unix)]
            let hints = [("SDL_VIDEODRIVER", "wayland,x11"), ("SDL_VIDEO_HIGHDPI_DISABLED", "0")];
            #[cfg(not(unix))]
            let hints = [("SDL_VIDEO_HIGHDPI_DISABLED", "0")];
            for (name, value) in hints {
                let (name, value) = (c_text(name)?, c_text(value)?);
                SDL_SetHint(name.as_c_str().as_ptr(), value.as_c_str().as_ptr());
            }
            if SDL_InitSubSystem(INIT_VIDEO | INIT_PADS) != 0 {
                return Err(error("connecting to the desktop"));
            }
            let title = c_text(title)?;
            let flags = WINDOW_VULKAN | WINDOW_RESIZABLE | WINDOW_HIGH_DPI | more;
            let (w, h) = (width as i32, height as i32);
            let handle = SDL_CreateWindow(title.as_c_str().as_ptr(), CENTERED, CENTERED, w, h, flags);
            if handle.is_null() {
                let why = error("opening a window");
                SDL_QuitSubSystem(INIT_VIDEO | INIT_PADS);
                return Err(why);
            }
            let driver = text(SDL_GetCurrentVideoDriver());
            Ok(Self { handle, closed: false, pads: Vec::new(), driver })
        }
    }

    /// Vulkan extensions that `surface` needs.
    pub fn extensions(&self) -> Result<Vec<String>, String> {
        let mut names: [*const c_char; 16] = [null(); 16];
        let mut count = 16u32;
        unsafe {
            if SDL_Vulkan_GetInstanceExtensions(self.handle, &mut count, names.as_mut_ptr()) == 0 {
                return Err(error("asking what the window needs"));
            }
            Ok(names[..count as usize].iter().map(|n| text(*n)).collect())
        }
    }

    /// A Vulkan surface. Whoever takes it destroys it, before this window closes.
    pub fn surface(&self, instance: *mut c_void) -> Result<u64, String> {
        let mut surface = 0;
        if unsafe { SDL_Vulkan_CreateSurface(self.handle, instance, &mut surface) } == 0 {
            return Err(error("connecting Vulkan to the window"));
        }
        Ok(surface)
    }

    /// Replaces `events` with what happened since the last call.
    pub fn poll(&mut self, events: &mut Vec<Event>) {
        events.clear();
        let mut raw = RawEvent { words: [0; 8] };
        while unsafe { SDL_PollEvent(&mut raw) } != 0 {
            match raw.kind() {
                0x653 => events.extend(self.connect(raw.device())),
                0x654 => self.disconnect(raw.device() as u32),
                _ => {}
            }
            let event = raw.decode();
            self.closed |= event == Some(Event::Close);
            events.extend(event);
        }
    }

    fn connect(&mut self, index: i32) -> Option<Event> {
        unsafe {
            let pad = SDL_GameControllerOpen(index);
            if pad.is_null() {
                return None;
            }
            let id = SDL_JoystickInstanceID(SDL_GameControllerGetJoystick(pad)) as u32;
            if self.pads.iter().any(|p| p.0 == id) {
                SDL_GameControllerClose(pad);
                return None;
            }
            self.pads.push((id, pad));
            Some(Event::Pad { pad: id, connected: true })
        }
    }

    fn disconnect(&mut self, id: u32) {
        self.pads.retain(|(pad, handle)| {
            if *pad == id {
                unsafe { SDL_GameControllerClose(*handle) };
            }
            *pad != id
        });
    }

    /// Shakes a pad: slow and strong, fast and light, each from 0 to 1.
    pub fn rumble(&mut self, pad: u32, slow: f32, fast: f32, seconds: f32) {
        let level = |v: f32| (v.clamp(0.0, 1.0) * 65535.0) as u16;
        if let Some((_, handle)) = self.pads.iter().find(|p| p.0 == pad) {
            unsafe { SDL_GameControllerRumble(*handle, level(slow), level(fast), (seconds.clamp(0.0, 10.0) * 1000.0) as u32) };
        }
    }

    pub fn closed(&self) -> bool {
        self.closed
    }

    pub fn pixels(&self) -> [u32; 2] {
        let (mut w, mut h) = (0, 0);
        unsafe { SDL_Vulkan_GetDrawableSize(self.handle, &mut w, &mut h) };
        [w.max(0) as u32, h.max(0) as u32]
    }

    /// The size in points, as mouse positions use.
    pub fn points(&self) -> [u32; 2] {
        let (mut w, mut h) = (0, 0);
        unsafe { SDL_GetWindowSize(self.handle, &mut w, &mut h) };
        [w.max(0) as u32, h.max(0) as u32]
    }

    pub fn set_title(&mut self, title: &str) {
        if let Ok(title) = c_text(title) {
            unsafe { SDL_SetWindowTitle(self.handle, title.as_c_str().as_ptr()) };
        }
    }

    pub fn set_fullscreen(&mut self, on: bool) {
        unsafe { SDL_SetWindowFullscreen(self.handle, if on { FULLSCREEN_DESKTOP } else { 0 }) };
    }

    /// Hides the pointer and keeps it in the window, so that only its movement counts.
    pub fn capture_mouse(&mut self, on: bool) {
        unsafe { SDL_SetRelativeMouseMode(on as i32) };
    }

    /// Whether `Event::Text` comes.
    pub fn set_typing(&mut self, on: bool) {
        unsafe {
            if on {
                SDL_StartTextInput();
            } else {
                SDL_StopTextInput();
            }
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            for (_, pad) in &self.pads {
                SDL_GameControllerClose(*pad);
            }
            SDL_DestroyWindow(self.handle);
            SDL_QuitSubSystem(INIT_VIDEO | INIT_PADS);
        }
    }
}
