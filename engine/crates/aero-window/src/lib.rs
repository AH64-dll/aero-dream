//! The desktop: a window and what a person does with keyboard, mouse and pads. Everything is asked of the system
//! directly; no library has to be there when the program is built. Windows goes through `SDL2.dll`, which lies
//! beside the program.
//!
//! ```no_run
//! let mut window = aero_window::Window::open("Game", 1280, 720).unwrap();
//! let mut events = Vec::new();
//! while !window.closed() {
//!     window.poll(&mut events);
//! }
//! ```
mod events;
mod keys;
#[cfg_attr(windows, path = "pads_windows.rs")]
mod pads;
#[cfg(unix)]
mod protocols;
mod sdl;
mod system;
#[cfg(unix)]
mod typing;
#[cfg(unix)]
mod wayland;
mod window;

pub use events::{Axis, Button, Event};
pub use keys::Key;
pub use window::Window;

/// Shows a message and waits until it is read. Linux has no such thing that is always there, so it prints it.
pub fn say(title: &str, text: &str) {
    system::say(title, text);
}
