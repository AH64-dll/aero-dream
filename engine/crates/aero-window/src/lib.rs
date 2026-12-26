//! The desktop: a window and what a person does with keyboard, mouse and pads. Everything is asked of the system
//! directly; no library has to be there when the program is built.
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
mod pads;
mod protocols;
mod sdl;
mod system;
mod typing;
mod wayland;
mod window;

pub use events::{Axis, Button, Event};
pub use keys::Key;
pub use window::Window;
