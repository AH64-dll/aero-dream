//! Game pads on Windows, through SDL2, which knows how those of all makers name their buttons. They are asked how they
//! stand, so that the window's messages don't matter here.
use crate::sdl::LIBRARY;
use crate::system::{functions, Library};
use crate::{Axis, Button, Event};
use std::ffi::c_void;
use std::time::{Duration, Instant};

const INIT_PADS: u32 = 0x2000;
/// How often new pads are looked for.
const LOOK: Duration = Duration::from_millis(1000);

/// In SDL's order, from 0.
const BUTTONS: [Button; 15] = [
    Button::South,
    Button::East,
    Button::West,
    Button::North,
    Button::Back,
    Button::Guide,
    Button::Start,
    Button::LeftStick,
    Button::RightStick,
    Button::LeftShoulder,
    Button::RightShoulder,
    Button::Up,
    Button::Down,
    Button::Left,
    Button::Right,
];
const AXES: [Axis; 6] = [Axis::LeftX, Axis::LeftY, Axis::RightX, Axis::RightY, Axis::LeftTrigger, Axis::RightTrigger];

functions! { Sdl {
    SDL_InitSubSystem(u32) -> i32;
    SDL_QuitSubSystem(u32);
    SDL_NumJoysticks() -> i32;
    SDL_IsGameController(i32) -> i32;
    SDL_JoystickGetDeviceInstanceID(i32) -> i32;
    SDL_GameControllerOpen(i32) -> *mut c_void;
    SDL_GameControllerClose(*mut c_void);
    SDL_GameControllerGetAttached(*mut c_void) -> i32;
    SDL_GameControllerUpdate();
    SDL_GameControllerGetButton(*mut c_void, i32) -> u8;
    SDL_GameControllerGetAxis(*mut c_void, i32) -> i16;
    SDL_GameControllerRumble(*mut c_void, u16, u16, u32) -> i32;
} }

struct Pad {
    id: u32,
    /// SDL's number, which it never gives twice.
    number: i32,
    handle: *mut c_void,
    held: u32,
    axes: [i16; 6],
}

#[derive(Default)]
pub struct Pads {
    sdl: Option<Sdl>,
    pads: Vec<Pad>,
    looked: Option<Instant>,
    /// SDL isn't there or has no pads, so nobody asks again.
    is_off: bool,
    next: u32,
}

/// From -1 to 1, though a stick goes one step further to one side.
fn part(value: i16) -> f32 {
    (value as f32 / 32767.0).max(-1.0)
}

impl Pads {
    fn start(&mut self) -> Option<Sdl> {
        if self.sdl.is_none() && !self.is_off {
            let sdl = Library::open(LIBRARY).and_then(|l| Sdl::load(&l)).ok();
            self.sdl = sdl.filter(|s| (s.SDL_InitSubSystem)(INIT_PADS) == 0);
            self.is_off = self.sdl.is_none();
        }
        self.sdl
    }

    /// What happened since the last call.
    pub fn poll(&mut self, out: &mut Vec<Event>) {
        let Some(sdl) = self.start() else { return };
        (sdl.SDL_GameControllerUpdate)();
        self.pads.retain(|pad| {
            let is_there = (sdl.SDL_GameControllerGetAttached)(pad.handle) != 0;
            if !is_there {
                (sdl.SDL_GameControllerClose)(pad.handle);
                out.push(Event::Pad { pad: pad.id, connected: false });
            }
            is_there
        });
        if self.looked.map_or(true, |t| t.elapsed() > LOOK) {
            self.looked = Some(Instant::now());
            self.look(&sdl, out);
        }
        for pad in &mut self.pads {
            for (i, button) in BUTTONS.into_iter().enumerate() {
                let down = (sdl.SDL_GameControllerGetButton)(pad.handle, i as i32) != 0;
                if (pad.held >> i & 1 != 0) != down {
                    pad.held ^= 1 << i;
                    out.push(Event::PadButton { pad: pad.id, button, down });
                }
            }
            for (i, axis) in AXES.into_iter().enumerate() {
                let now = (sdl.SDL_GameControllerGetAxis)(pad.handle, i as i32);
                if pad.axes[i] != now {
                    pad.axes[i] = now;
                    out.push(Event::PadAxis { pad: pad.id, axis, value: part(now) });
                }
            }
        }
    }

    fn look(&mut self, sdl: &Sdl, out: &mut Vec<Event>) {
        for i in 0..(sdl.SDL_NumJoysticks)().clamp(0, 64) {
            let number = (sdl.SDL_JoystickGetDeviceInstanceID)(i);
            if (sdl.SDL_IsGameController)(i) == 0 || self.pads.iter().any(|p| p.number == number) {
                continue;
            }
            let handle = (sdl.SDL_GameControllerOpen)(i);
            if handle.is_null() {
                continue;
            }
            out.push(Event::Pad { pad: self.next, connected: true });
            self.pads.push(Pad { id: self.next, number, handle, held: 0, axes: [0; 6] });
            self.next += 1;
        }
    }

    /// Shakes all pads: slow and strong, fast and light, each from 0 to 1.
    pub fn rumble(&mut self, slow: f32, fast: f32, seconds: f32) {
        let Some(sdl) = self.sdl else { return };
        let level = |v: f32| (v.clamp(0.0, 1.0) * 65535.0) as u16;
        for pad in &self.pads {
            // One that can't says no.
            (sdl.SDL_GameControllerRumble)(pad.handle, level(slow), level(fast), (seconds.clamp(0.0, 10.0) * 1000.0) as u32);
        }
    }
}

impl Drop for Pads {
    fn drop(&mut self) {
        let Some(sdl) = self.sdl else { return };
        self.pads.iter().for_each(|p| (sdl.SDL_GameControllerClose)(p.handle));
        (sdl.SDL_QuitSubSystem)(INIT_PADS);
    }
}
