use crate::{Eye, Renderer, Result, Scene, Targets};
use aero_gpu::{Commands, Gpu, Memory};

/// A finished picture in the CPU's memory: 4 bytes for each pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Picture {
    /// Draws a scene that stands still a few times, so that its edges and shadows are as smooth as in a game.
    pub fn take(
        gpu: &mut Gpu,
        renderer: &mut Renderer,
        scene: &Scene,
        eye: &Eye,
        size: [u32; 2],
    ) -> Result<Picture> {
        let mut targets = Targets::new(gpu, size, 1.0)?;
        let picture = (|| {
            for _ in 0..16 {
                let mut c = gpu.begin()?;
                renderer.draw(&mut c, &mut targets, scene, eye, 1.0, 1.0)?;
                c.submit()?;
            }
            Self::copy(gpu, &targets)
        })();
        targets.destroy(gpu);
        picture
    }

    pub fn copy(gpu: &mut Gpu, targets: &Targets) -> Result<Picture> {
        let [width, height] = targets.output.size();
        let count = (width * height * 4) as usize;
        let buffer = gpu.buffer(count as u64, Memory::Readback)?;
        let copied = gpu.now(|c| {
            c.barrier(Commands::ALL, Commands::COPY);
            c.read_image(&targets.output, &buffer);
            Ok(())
        });
        let pixels = copied.map(|_| buffer.read(0, count));
        gpu.destroy_buffer(&buffer);
        Ok(Picture {
            width,
            height,
            pixels: pixels?,
        })
    }
}
