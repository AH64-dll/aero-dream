//! The desktop: a window, its input, and sound output. SDL2 does the work for now, and only this crate knows that.
//!
//! ```no_run
//! let mut window = aero_window::Window::open("Game", 1280, 720).unwrap();
//! let mut events = Vec::new();
//! while !window.closed() {
//!     window.poll(&mut events);
//! }
//! ```
mod audio;
mod events;
mod keys;
mod sdl;
mod window;

pub use audio::AudioOut;
pub use events::{Axis, Button, Event};
pub use keys::Key;
pub use window::Window;
