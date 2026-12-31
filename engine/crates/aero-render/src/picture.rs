use crate::told::{Asked, BRIGHT};
use crate::{Eye, Renderer, Result, Scene, Sight, Sights, Tag, Targets, Told};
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
/// The plain way knows no earlier pictures: one asks what is seen, and one is for looking at.
const PLAIN_FRAMES: u32 = 2;
/// The first of them that show only a part, if one is asked for. Those before find out about light and exposure.
const PART_FROM: u32 = 10;

impl Picture {
    /// Draws a scene that stands still a few times, so that its edges and shadows are as smooth as in a game.
    pub fn take(
        gpu: &mut Gpu,
        renderer: &mut Renderer,
        scene: &Scene,
        eye: &Eye,
        size: [u32; 2],
    ) -> Result<Picture> {
        Self::named(gpu, renderer, scene, eye, eye, size, None)
    }

    /// The same, with words on the things in it. `name` gives none for those that need no words.
    pub fn named(
        gpu: &mut Gpu,
        renderer: &mut Renderer,
        scene: &Scene,
        eye: &Eye,
        // Where it was one tick ago: only the last picture is of now, so that what moves is smeared as in the game.
        before: &Eye,
        size: [u32; 2],
        name: Option<&dyn Fn(&Sight) -> Option<String>>,
    ) -> Result<Picture> {
        Self::explained(gpu, renderer, scene, [eye, before], size, name, 0, None).map(|both| both.0)
    }

    /// The same. `part` shows one of the things that make up the picture instead, by its number among `PART_` in frame.glsl.
    /// And tells all about the pixel that is `asked`.
    #[allow(clippy::too_many_arguments)]
    pub fn explained(
        gpu: &mut Gpu,
        renderer: &mut Renderer,
        scene: &Scene,
        [eye, before]: [&Eye; 2],
        size: [u32; 2],
        name: Option<&dyn Fn(&Sight) -> Option<String>>,
        part_shown: u32,
        asked: Option<[u32; 2]>,
    ) -> Result<(Picture, Option<Told>)> {
        let mut targets = Targets::new(gpu, size, 1.0)?;
        let told = match asked.map(|_| Asked::new(gpu)).transpose() {
            Ok(told) => told,
            Err(why) => {
                targets.destroy(gpu);
                return Err(why);
            }
        };
        let picture = (|| {
            let is_quick = part_shown <= BRIGHT && asked.is_none() && renderer.is_quick(gpu, scene);
            let frames = if is_quick { PLAIN_FRAMES } else { FRAMES };
            for i in 0..frames {
                let mut c = gpu.begin()?;
                let is_last = i == frames - 1;
                renderer.tells_owners = name.is_some();
                renderer.part = if part_shown <= BRIGHT || i >= PART_FROM { part_shown } else { 0 };
                renderer.is_fresh = part_shown > BRIGHT && i == PART_FROM;
                renderer.asked = told.as_ref().zip(asked).filter(|_| is_last).map(|(t, [x, y])| ([x as i32, y as i32], t.address()));
                // Names belong where things are now.
                let is_now = is_last || name.is_some() || eye.cuts_from(before);
                let (from, part, seconds) = (if is_now { eye } else { before }, is_now as u32 as f32, if is_last { 1.0 / 60.0 } else { 1.0 });
                renderer.draw(&mut c, &mut targets, scene, from, part, seconds)?;
                let Some(name) = name.filter(|_| i == frames - 2) else {
                    c.submit()?;
                    continue;
                };
                // What can be seen gets its name in the last frame.
                let mut sights = Sights::new();
                let asked = sights.ask(&mut c, renderer, &targets, from).and_then(|_| c.submit());
                let seen = asked.and_then(|_| sights.latest(gpu, scene));
                sights.destroy(gpu);
                let tag = |s: &Sight| Some(Tag { text: name(s)?, at: s.at });
                renderer.tags = seen?.iter().filter_map(tag).collect();
            }
            let picture = Self::copy(gpu, &targets)?;
            Ok((picture, told.as_ref().map(|t| t.read(renderer))))
        })();
        renderer.tags.clear();
        renderer.tells_owners = false;
        (renderer.part, renderer.is_fresh, renderer.asked) = (0, false, None);
        // A frame that failed may leave others that still run and write to it.
        let _ = gpu.wait();
        if let Some(told) = told {
            told.destroy(gpu);
        }
        targets.destroy(gpu);
        picture
    }

    /// One more picture of a film: drawn once, on top of what `targets` remember, as in a game. The first one settles.
    pub fn next(gpu: &mut Gpu, renderer: &mut Renderer, scene: &Scene, targets: &mut Targets, eye: &Eye, before: &Eye) -> Result<()> {
        // When seeking or cutting the new shot has no usable history. Settle
        // exposure, GI and antialiasing on the incoming side of the cut.
        let cut = targets.last_eye.as_ref().is_some_and(|prev|eye.cuts_from(prev)) || eye.cuts_from(before);
        if cut {targets.cut();}
        let settles = if renderer.is_quick(gpu, scene) { 1 } else { FRAMES };
        for _ in 0..if targets.frames == 0 { settles } else { 0 } {
            let mut c = gpu.begin()?;
            let (settle,part) = if cut {(eye,1.0)}else{(before,0.0)};
            renderer.draw(&mut c, targets, scene, settle, part, 1.0)?;
            c.submit()?;
        }
        let mut c = gpu.begin()?;
        renderer.draw(&mut c, targets, scene, eye, 1.0, scene.dt.max(1e-3))?;
        c.submit()?;
        Ok(())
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
