use crate::{Eye, Renderer, Result, Scene, Sight, Sights, Tag, Targets};
use aero_gpu::{Commands, Gpu, Memory};

/// A finished picture in the CPU's memory: 4 bytes for each pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Enough for smooth edges, and for light to get round a few corners.
const FRAMES: u32 = 24;

impl Picture {
    /// Draws a scene that stands still a few times, so that its edges and shadows are as smooth as in a game.
    pub fn take(
        gpu: &mut Gpu,
        renderer: &mut Renderer,
        scene: &Scene,
        eye: &Eye,
        size: [u32; 2],
    ) -> Result<Picture> {
        Self::named(gpu, renderer, scene, eye, size, None)
    }

    /// The same, with words on the things in it. `name` gives none for those that need no words.
    pub fn named(
        gpu: &mut Gpu,
        renderer: &mut Renderer,
        scene: &Scene,
        eye: &Eye,
        size: [u32; 2],
        name: Option<&dyn Fn(&Sight) -> Option<String>>,
    ) -> Result<Picture> {
        let mut targets = Targets::new(gpu, size, 1.0)?;
        let picture = (|| {
            for i in 0..FRAMES {
                let mut c = gpu.begin()?;
                renderer.draw(&mut c, &mut targets, scene, eye, 1.0, 1.0)?;
                let Some(name) = name.filter(|_| i == FRAMES - 2) else {
                    c.submit()?;
                    continue;
                };
                // What can be seen gets its name in the last frame.
                let mut sights = Sights::new();
                let asked = sights.ask(&mut c, renderer, &targets, scene, eye).and_then(|_| c.submit());
                let seen = asked.and_then(|_| sights.latest(gpu));
                sights.destroy(gpu);
                let tag = |s: &Sight| Some(Tag { text: name(s)?, at: s.at });
                renderer.tags = seen?.iter().filter_map(tag).collect();
            }
            Self::copy(gpu, &targets)
        })();
        renderer.tags.clear();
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
