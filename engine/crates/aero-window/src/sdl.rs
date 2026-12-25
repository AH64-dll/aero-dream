//! The few SDL2 functions that we call, declared by hand from its documentation.
use std::ffi::{c_char, c_void};

pub const INIT_AUDIO: u32 = 0x10;
pub const INIT_VIDEO: u32 = 0x20;
pub const INIT_PADS: u32 = 0x2000;
pub const CENTERED: i32 = 0x2fff_0000;
pub const WINDOW_RESIZABLE: u32 = 0x20;
pub const WINDOW_HIDDEN: u32 = 0x8;
pub const WINDOW_VULKAN: u32 = 0x1000_0000;
pub const WINDOW_HIGH_DPI: u32 = 0x2000;
pub const FULLSCREEN_DESKTOP: u32 = 0x1001;
pub const AUDIO_F32: u16 = 0x8120;

/// `SDL_Event`, a union of 56 bytes, as words.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RawEvent {
    pub words: [u64; 8],
}

pub type AudioCallback = extern "C" fn(*mut c_void, *mut u8, i32);

#[repr(C)]
pub struct AudioSpec {
    pub rate: i32,
    pub format: u16,
    pub channels: u8,
    pub silence: u8,
    pub frames: u16,
    pub padding: u16,
    pub size: u32,
    pub callback: AudioCallback,
    pub user: *mut c_void,
}

#[cfg(not(windows))]
#[cfg_attr(not(feature = "rattle"), link(name = "libSDL2-2.0.so.0", kind = "dylib", modifiers = "+verbatim"))]
unsafe extern "C" {
    pub fn SDL_InitSubSystem(flags: u32) -> i32;
    pub fn SDL_QuitSubSystem(flags: u32);
    pub fn SDL_GetError() -> *const c_char;
    pub fn SDL_SetHint(name: *const c_char, value: *const c_char) -> i32;
    pub fn SDL_GetCurrentVideoDriver() -> *const c_char;
    pub fn SDL_CreateWindow(title: *const c_char, x: i32, y: i32, w: i32, h: i32, flags: u32) -> *mut c_void;
    pub fn SDL_DestroyWindow(window: *mut c_void);
    pub fn SDL_SetWindowTitle(window: *mut c_void, title: *const c_char);
    pub fn SDL_SetWindowFullscreen(window: *mut c_void, flags: u32) -> i32;
    pub fn SDL_GetWindowSize(window: *mut c_void, w: *mut i32, h: *mut i32);
    pub fn SDL_Vulkan_GetDrawableSize(window: *mut c_void, w: *mut i32, h: *mut i32);
    pub fn SDL_Vulkan_GetInstanceExtensions(window: *mut c_void, count: *mut u32, names: *mut *const c_char) -> i32;
    pub fn SDL_Vulkan_CreateSurface(window: *mut c_void, instance: *mut c_void, surface: *mut u64) -> i32;
    pub fn SDL_PollEvent(event: *mut RawEvent) -> i32;
    pub fn SDL_SetRelativeMouseMode(on: i32) -> i32;
    pub fn SDL_StartTextInput();
    pub fn SDL_StopTextInput();
    pub fn SDL_GameControllerOpen(index: i32) -> *mut c_void;
    pub fn SDL_GameControllerClose(pad: *mut c_void);
    pub fn SDL_GameControllerGetJoystick(pad: *mut c_void) -> *mut c_void;
    pub fn SDL_JoystickInstanceID(joystick: *mut c_void) -> i32;
    pub fn SDL_GameControllerRumble(pad: *mut c_void, low: u16, high: u16, ms: u32) -> i32;
    pub fn SDL_OpenAudioDevice(name: *const c_char, capture: i32, want: *const AudioSpec, got: *mut AudioSpec, change: i32) -> u32;
    pub fn SDL_PauseAudioDevice(device: u32, paused: i32);
    pub fn SDL_CloseAudioDevice(device: u32);
}

#[cfg(windows)]
mod win_sdl {
    use super::*;
    use std::sync::OnceLock;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *const c_void;
    }

    /// The one beside the program or in a folder above it, as in `engine/` for `engine/target/release`. Else Windows
    /// looks, among other places in PATH.
    fn library() -> *mut c_void {
        use std::os::windows::ffi::OsStrExt;
        let load = |path: &std::path::Path| {
            let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            // The name ends with a zero, and SDL's own start code may run on any thread.
            unsafe { LoadLibraryW(name.as_ptr()) }
        };
        let own = std::env::current_exe().unwrap_or_default();
        let near = own.ancestors().skip(1).take(4).map(|f| f.join("SDL2.dll")).filter(|f| f.is_file());
        near.map(|f| load(&f)).find(|dll| !dll.is_null()).unwrap_or_else(|| load("SDL2.dll".as_ref()))
    }

    macro_rules! sdl_table {
        ($(pub fn $name:ident($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)?;)*) => {
            #[allow(non_snake_case)]
            struct SdlLib {
                $($name: unsafe extern "C" fn($($ty),*) $(-> $ret)?,)*
            }

            fn lib() -> &'static SdlLib {
                static LIB: OnceLock<SdlLib> = OnceLock::new();
                LIB.get_or_init(|| unsafe {
                    let dll = library();
                    assert!(!dll.is_null(), "SDL2.dll not found: put it next to the program or in PATH");
                    SdlLib {
                        $(
                            $name: {
                                let sym_name = concat!(stringify!($name), "\0");
                                let p = GetProcAddress(dll, sym_name.as_ptr().cast());
                                assert!(!p.is_null(), "SDL2.dll missing symbol {}", stringify!($name));
                                std::mem::transmute(p)
                            },
                        )*
                    }
                })
            }

            $(
                #[allow(non_snake_case)]
                pub unsafe fn $name($($arg: $ty),*) $(-> $ret)? {
                    unsafe { (lib().$name)($($arg),*) }
                }
            )*
        };
    }

    sdl_table! {
        pub fn SDL_InitSubSystem(flags: u32) -> i32;
        pub fn SDL_QuitSubSystem(flags: u32);
        pub fn SDL_GetError() -> *const c_char;
        pub fn SDL_SetHint(name: *const c_char, value: *const c_char) -> i32;
        pub fn SDL_GetCurrentVideoDriver() -> *const c_char;
        pub fn SDL_CreateWindow(title: *const c_char, x: i32, y: i32, w: i32, h: i32, flags: u32) -> *mut c_void;
        pub fn SDL_DestroyWindow(window: *mut c_void);
        pub fn SDL_SetWindowTitle(window: *mut c_void, title: *const c_char);
        pub fn SDL_SetWindowFullscreen(window: *mut c_void, flags: u32) -> i32;
        pub fn SDL_GetWindowSize(window: *mut c_void, w: *mut i32, h: *mut i32);
        pub fn SDL_Vulkan_GetDrawableSize(window: *mut c_void, w: *mut i32, h: *mut i32);
        pub fn SDL_Vulkan_GetInstanceExtensions(window: *mut c_void, count: *mut u32, names: *mut *const c_char) -> i32;
        pub fn SDL_Vulkan_CreateSurface(window: *mut c_void, instance: *mut c_void, surface: *mut u64) -> i32;
        pub fn SDL_PollEvent(event: *mut RawEvent) -> i32;
        pub fn SDL_SetRelativeMouseMode(on: i32) -> i32;
        pub fn SDL_StartTextInput();
        pub fn SDL_StopTextInput();
        pub fn SDL_GameControllerOpen(index: i32) -> *mut c_void;
        pub fn SDL_GameControllerClose(pad: *mut c_void);
        pub fn SDL_GameControllerGetJoystick(pad: *mut c_void) -> *mut c_void;
        pub fn SDL_JoystickInstanceID(joystick: *mut c_void) -> i32;
        pub fn SDL_GameControllerRumble(pad: *mut c_void, low: u16, high: u16, ms: u32) -> i32;
        pub fn SDL_OpenAudioDevice(name: *const c_char, capture: i32, want: *const AudioSpec, got: *mut AudioSpec, change: i32) -> u32;
        pub fn SDL_PauseAudioDevice(device: u32, paused: i32);
        pub fn SDL_CloseAudioDevice(device: u32);
    }
}

#[cfg(windows)]
pub use win_sdl::*;

/// SDL's text for the last error on this thread.
pub fn error(what: &str) -> String {
    format!("{what}: {}", unsafe { text(SDL_GetError()) })
}

/// # Safety
/// `at` is null or points to bytes that end in 0.
pub unsafe fn text(at: *const c_char) -> String {
    let mut bytes = Vec::new();
    let mut at = at as *const u8;
    if !at.is_null() {
        while unsafe { *at } != 0 && bytes.len() < 4096 {
            bytes.push(unsafe { *at });
            at = unsafe { at.add(1) };
        }
    }
    String::from_utf8_lossy(&bytes).to_string()
}
