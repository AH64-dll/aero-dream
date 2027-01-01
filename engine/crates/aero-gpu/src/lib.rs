//! A thin, fast layer over Vulkan 1.3 for one queue, bindless resources and buffer addresses.
//!
//! - Shaders reach every texture by number and every buffer by address, so nothing is bound per draw.
//! - Images stay in the general layout, so a barrier only says which stage waits for which.
//! - Destroying something is safe at once: it really goes when no frame uses it any more.
//!
//! ```no_run
//! let mut gpu = aero_gpu::Gpu::new(&aero_gpu::Options::default()).unwrap();
//! let frame = gpu.begin().unwrap();
//! // frame.dispatch(..)
//! frame.submit().unwrap();
//! ```
mod commands;
mod device;
mod frame;
mod load;
mod memory;
mod pipeline;
mod rays;
mod resources;
mod swapchain;
mod timing;
pub mod vk;

pub use commands::{Commands, Pass, Target};
pub use device::{has_vulkan, is_there, Gpu, Options, Prefer};
pub use load::NEEDS;
pub use pipeline::{Compiler, ComputeDesc, Cull, Pipeline, RasterDesc, Shader, Stage};
pub use rays::{Build, Geometry, Instance, Structure};
pub use resources::{Buffer, Format, Image, ImageDesc, Memory, Slice};
pub use swapchain::Swapchain;
pub use timing::Timings;

/// Says what failed, for a person or an agent to read.
pub type Result<T> = std::result::Result<T, String>;

/// How many frames the CPU may be ahead of the GPU.
pub const FRAMES: usize = 2;

/// What errors say after which only a new `Gpu` works.
pub const LOST: &str = "the GPU stopped responding";

pub(crate) fn check(code: i32, what: &str) -> Result<()> {
    if code >= 0 {
        return Ok(());
    }
    let name = match code {
        vk::ERROR_OUT_OF_HOST_MEMORY => "out of memory",
        vk::ERROR_OUT_OF_DEVICE_MEMORY => "out of GPU memory",
        vk::ERROR_DEVICE_LOST => LOST,
        vk::ERROR_INITIALIZATION_FAILED => "initialization failed",
        vk::ERROR_LAYER_NOT_PRESENT => "a layer is missing",
        vk::ERROR_EXTENSION_NOT_PRESENT => "an extension is missing",
        vk::ERROR_FEATURE_NOT_PRESENT => "a feature is missing",
        vk::ERROR_INCOMPATIBLE_DRIVER => "no usable Vulkan driver",
        vk::ERROR_SURFACE_LOST_KHR => "the window's surface is gone",
        vk::ERROR_OUT_OF_DATE_KHR => "the window changed",
        _ => return Err(format!("{what}: Vulkan error {code}")),
    };
    Err(format!("{what}: {name}"))
}
