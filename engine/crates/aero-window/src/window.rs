use crate::pads::Pads;
use crate::sdl::Other;
#[cfg(unix)]
use crate::wayland::Desktop;
use crate::Event;
use std::ffi::c_void;

enum On {
    #[cfg(unix)]
    Wayland(Desktop),
    Other(Other),
}

pub struct Window {
    on: On,
    is_closed: bool,
    pads: Pads,
}

/// Does the same with whichever window it is.
macro_rules! either {
    ($window:expr, $it:ident => $does:expr) => {
        match $window {
            #[cfg(unix)]
            On::Wayland($it) => $does,
            On::Other($it) => $does,
        }
    };
}

impl Window {
    /// Opens at this size in points. A display that scales gives it more pixels: see `pixels`.
    pub fn open(title: &str, width: u32, height: u32) -> Result<Self, String> {
        if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) {
            return Err(format!("a window can't be {width}x{height}"));
        }
        Ok(Self { on: Self::connect(title, [width, height])?, is_closed: false, pads: Pads::default() })
    }

    #[cfg(windows)]
    fn connect(title: &str, size: [u32; 2]) -> Result<On, String> {
        Other::open(title, size).map(On::Other)
    }

    #[cfg(unix)]
    fn connect(title: &str, size: [u32; 2]) -> Result<On, String> {
        Ok(match Desktop::open(title, size, false) {
            Ok(desktop) => On::Wayland(desktop),
            // A window without a frame is still better than none.
            Err(why) => match Other::open(title, size) {
                Ok(other) => On::Other(other),
                Err(other) => On::Wayland(Desktop::open(title, size, true).map_err(|_| format!("no window: {why}, and {other}"))?),
            },
        })
    }

    /// Vulkan extensions that `surface` needs.
    pub fn extensions(&self) -> Result<Vec<String>, String> {
        match &self.on {
            #[cfg(unix)]
            On::Wayland(_) => Ok(vec!["VK_KHR_surface".into(), "VK_KHR_wayland_surface".into()]),
            On::Other(it) => it.extensions(),
        }
    }

    /// A Vulkan surface. Whoever takes it destroys it, before this window closes.
    pub fn surface(&self, instance: *mut c_void) -> Result<u64, String> {
        either!(&self.on, it => it.surface(instance))
    }

    /// Replaces `events` with what happened since the last call.
    pub fn poll(&mut self, events: &mut Vec<Event>) {
        events.clear();
        either!(&mut self.on, it => it.poll(events));
        self.pads.poll(events);
        self.is_closed |= events.contains(&Event::Close);
    }

    /// Shakes all pads: slow and strong, fast and light, each from 0 to 1.
    pub fn rumble(&mut self, slow: f32, fast: f32, seconds: f32) {
        self.pads.rumble(slow, fast, seconds);
    }

    pub fn closed(&self) -> bool {
        self.is_closed
    }

    /// Whether anybody can see it. Drawing for a window that nobody sees waits for ever on some desktops.
    pub fn is_seen(&self) -> bool {
        either!(&self.on, it => it.is_seen())
    }

    /// Asks to hear when the next picture that goes to the window was shown. False if this desktop never says that, and
    /// then the graphics card's driver has to keep the pace.
    pub fn ask_beat(&mut self) -> bool {
        match &mut self.on {
            #[cfg(unix)]
            On::Wayland(it) => it.ask_beat(),
            On::Other(_) => false,
        }
    }

    /// Waits for what `ask_beat` asked, but not longer than to this moment. Keys and mouse that come meanwhile aren't lost.
    #[cfg_attr(not(unix), allow(unused_variables))]
    pub fn rest(&mut self, end: std::time::Instant) {
        match &mut self.on {
            #[cfg(unix)]
            On::Wayland(it) => it.rest(end),
            On::Other(_) => {}
        }
    }

    /// Pictures in a second that the screen shows, or 0 if nobody knows.
    pub fn refresh(&self) -> f32 {
        match &self.on {
            #[cfg(unix)]
            On::Wayland(it) => it.refresh(),
            On::Other(_) => 0.0,
        }
    }

    pub fn pixels(&self) -> [u32; 2] {
        either!(&self.on, it => it.pixels())
    }

    /// The size in points, as mouse positions use.
    pub fn points(&self) -> [u32; 2] {
        either!(&self.on, it => it.points())
    }

    pub fn set_title(&mut self, title: &str) {
        either!(&mut self.on, it => it.set_title(title))
    }

    pub fn set_fullscreen(&mut self, on: bool) {
        either!(&mut self.on, it => it.set_fullscreen(on))
    }

    /// Hides the pointer and keeps it in the window, so that only its movement counts.
    pub fn capture_mouse(&mut self, on: bool) {
        either!(&mut self.on, it => it.capture_mouse(on))
    }

    /// Whether `Event::Text` comes.
    pub fn set_typing(&mut self, on: bool) {
        either!(&mut self.on, it => it.set_typing(on))
    }
}
