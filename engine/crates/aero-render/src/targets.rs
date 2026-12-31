use crate::kept::Kept;
use crate::Result;
use aero_gpu::{Buffer, Commands, Format, Gpu, Image, ImageDesc, Memory};
use aero_math::Mat4;

/// The images of one view. The screen has its own, and so has each kind of picture, since they remember frames.
pub struct Targets {
    /// What is drawn, and what comes out.
    pub size: [u32; 2],
    /// How many pixels there is room for. `size` may change from frame to frame up to that.
    pub room: [u32; 2],
    pub size_before: [u32; 2],
    pub output_size: [u32; 2],
    pub visible: Image,
    pub depth: Image,
    pub pyramid: Image,
    pub color: Image,
    pub normal: Image,
    pub motion: Image,
    pub glow: Image,
    pub dark: Image,
    pub light: Image,
    /// Smoke in front of every second pixel.
    pub air: Image,
    pub steady: [Image; 2],
    /// The joined frames with sprites and particles on top.
    pub topped: Image,
    /// How far everything is, for those on top.
    pub topped_depth: Image,
    /// How much of each pixel is solid and not sky, in this picture and the one before.
    pub covers: [Image; 2],
    pub covers_known: bool,
    /// The fastest movement in each square of 32 pixels, and near it.
    pub moved: [Image; 2],
    /// What is out of focus, from when somebody asks.
    unsharp: Option<[Image; 2]>,
    pub bloom: Image,
    /// The picture, ready to be shown.
    pub output: Image,
    pub meter: Buffer,
    /// Pixels that follow a ray, for one pass after the other.
    pub picked: Buffer,
    /// Lamps' light that arrives, and all of it.
    pub lamps: [Image; 2],
    /// The same without noise, of this frame and the last one, by turns.
    pub lamps_calm: [[Image; 2]; 2],
    /// Whether the sun is seen: raw, then calm ones by turns.
    pub sun_seen: [Image; 3],
    /// Light from everywhere, and where it leans, at every second pixel: raw, then calm ones by turns, then
    /// smooth ones for the picture.
    pub gathered: [[Image; 2]; 5],
    /// Mirrored light: raw, then calm ones by turns.
    pub mirror: [Image; 3],
    /// Light in the cells of fog in front of the eye, by turns, and their sums.
    pub fog: [Image; 3],
    /// Whether the last frame had fog.
    pub fog_known: bool,
    pub probes: crate::probes::Probes,
    /// Frames drawn so far.
    pub frames: u32,
    pub before: Mat4,
    pub(crate) last_eye: Option<crate::Eye>,
    /// What the plain way draws into, from when it is used.
    pub(crate) plain: Option<crate::plain::Images>,
    /// Shadows and light that the processor's own painting remembers for this view.
    pub(crate) painted: crate::plain_paint::Remembered,
    /// Whether the images of the other ways have their real size.
    has_all: bool,
    /// What this view draws.
    pub(crate) kept: Kept,
}

/// The picture that particles, sprites and trails are put on.
#[derive(Clone, Copy)]
pub(crate) struct Onto {
    pub image: Image,
    /// How much of it is the picture.
    pub size: [u32; 2],
    /// Numbers of images: how far everything is, and the colours of things.
    pub depth: u32,
    pub color: u32,
    pub meter: u64,
}

const FOG_LAYERS: u32 = 64;

fn levels(size: [u32; 2]) -> u32 {
    32 - size[0].max(size[1]).leading_zeros()
}

impl Targets {
    /// `scale` is how much of the output's width and height is really drawn.
    pub fn new(gpu: &mut Gpu, output_size: [u32; 2], scale: f32) -> Result<Targets> {
        let output_size = output_size.map(|n| n.clamp(16, 8192));
        let size = output_size.map(|n| ((n as f32 * scale.clamp(0.25, 1.0)).round() as u32).max(16));
        // A processor draws most scenes in the plain way, which needs none of the thirty images here.
        let is_plain = gpu.is_processor;
        Self::with(gpu, output_size, size, if is_plain { [[16; 2]; 2] } else { [size, output_size] }, !is_plain)
    }

    /// Makes room for all the other ways of drawing if there was none.
    pub(crate) fn complete(&mut self, gpu: &mut Gpu) -> Result<()> {
        if !self.has_all {
            let mut new = Self::with(gpu, self.output_size, self.room, [self.room, self.output_size], true)?;
            // Its pictures go on being the same ones for whoever reads them.
            new.size = self.size;
            std::mem::replace(self, new).destroy(gpu);
        }
        Ok(())
    }

    /// `large` is the real size of the images, those that are drawn into and those of the output.
    fn with(gpu: &mut Gpu, shown: [u32; 2], room: [u32; 2], large: [[u32; 2]; 2], has_all: bool) -> Result<Targets> {
        let [size, output_size] = large;
        let [width, height] = size;
        let base = ImageDesc { width, height, ..Default::default() };
        let mut image = |format, target| gpu.image(&ImageDesc { format, target, ..base });
        let (visible, depth) = (image(Format::Rg32u, true)?, image(Format::Depth, true)?);
        let (color, normal) = (image(Format::Rgba8, true)?, image(Format::Rgba16f, true)?);
        let (motion, glow) = (image(Format::Rgba16f, true)?, image(Format::Rgba16f, true)?);
        let (dark, light) = (image(Format::R8, false)?, image(Format::Rgba16f, false)?);
        let lamps = [image(Format::Rgba16f, false)?, image(Format::Rgba16f, false)?];
        let mirror = [image(Format::Rgba16f, false)?, image(Format::Rgba16f, false)?, image(Format::Rgba16f, false)?];
        // With 8 bits, the last steps to light or shadow would be lost.
        let sun_seen = [image(Format::R8, false)?, image(Format::R16f, false)?, image(Format::R16f, false)?];
        let mut two = || Ok::<_, String>([image(Format::Rgba16f, false)?, image(Format::Rgba16f, false)?]);
        let lamps_calm = [two()?, two()?];
        let mut two = || {
            let desc = ImageDesc { width: size[0].div_ceil(2), height: size[1].div_ceil(2), format: Format::Rgba16f, ..Default::default() };
            Ok::<_, String>([gpu.image(&desc)?, gpu.image(&desc)?])
        };
        let gathered = [two()?, two()?, two()?, two()?, two()?];
        let air = gpu.image(&ImageDesc { width: size[0].div_ceil(2), height: size[1].div_ceil(2), format: Format::Rgba16f, ..Default::default() })?;
        let desc = ImageDesc { width: size[0].div_ceil(12), height: size[1].div_ceil(12), depth: FOG_LAYERS, format: Format::Rgba16f, ..Default::default() };
        let fog = [gpu.image(&desc)?, gpu.image(&desc)?, gpu.image(&desc)?];
        let half = size.map(|n| n.div_ceil(2).next_power_of_two());
        let pyramid = gpu.image(&ImageDesc { width: half[0], height: half[1], mips: levels(half), format: Format::R32f, ..base })?;
        let [width, height] = output_size;
        let full = ImageDesc { width, height, ..Default::default() };
        let steady = [
            gpu.image(&ImageDesc { format: Format::Rgba16f, ..full })?,
            gpu.image(&ImageDesc { format: Format::Rgba16f, ..full })?,
        ];
        let topped = gpu.image(&ImageDesc { format: Format::Rgba16f, target: true, ..full })?;
        let topped_depth = gpu.image(&ImageDesc { format: Format::R32f, ..full })?;
        let cover = ImageDesc { format: Format::R8, ..full };
        let covers = [gpu.image(&cover)?, gpu.image(&cover)?];
        let squares = ImageDesc { width: width.div_ceil(32), height: height.div_ceil(32), format: Format::Rg16f, ..Default::default() };
        let moved = [gpu.image(&squares)?, gpu.image(&squares)?];
        let small = output_size.map(|n| n.div_ceil(2));
        let bloom = gpu.image(&ImageDesc {
            width: small[0],
            height: small[1],
            mips: levels(small).min(7),
            format: Format::Rgba16f,
            ..Default::default()
        })?;
        let output = gpu.image(&ImageDesc { width: shown[0], height: shown[1], target: true, ..Default::default() })?;
        let meter = gpu.buffer(16, Memory::Gpu)?;
        let picked = gpu.buffer(16 + 4 * size[0] as u64 * size[1] as u64, Memory::Gpu)?;
        let probes = crate::probes::Probes::new(gpu, size[0].div_ceil(2) * size[1].div_ceil(2))?;
        Ok(Targets {
            lamps,
            lamps_calm,
            mirror,
            gathered,
            sun_seen,
            fog,
            fog_known: false,
            probes,
            size: room,
            room,
            size_before: room,
            output_size: shown,
            visible,
            depth,
            pyramid,
            color,
            normal,
            motion,
            glow,
            dark,
            light,
            air,
            steady,
            topped,
            topped_depth,
            covers,
            covers_known: false,
            moved,
            unsharp: None,
            bloom,
            output,
            meter,
            picked,
            frames: 0,
            before: Mat4::IDENTITY,
            last_eye: None,
            plain: None,
            painted: Default::default(),
            has_all,
            kept: Kept::default(),
        })
    }

    /// Whose each pixel was in the last picture, for which `Renderer::tells_owners` was set.
    pub fn owners(&self) -> &Image {
        if let Some([owners, _]) = self.painted.pages.as_ref().filter(|_| !self.has_all) {
            return owners;
        }
        self.plain.as_ref().and_then(|p| p.owners.as_ref()).filter(|_| !self.has_all).unwrap_or(&self.visible)
    }

    /// Where light things in front of all else are drawn, unless this is a plain picture.
    pub(crate) fn top(&self) -> Onto {
        Onto { image: self.topped, size: self.output_size, depth: self.topped_depth.texture, color: self.color.texture, meter: self.meter.address }
    }

    /// Starts with the light in the air that another view already knows.
    pub fn learn(&mut self, c: &mut Commands, other: &Targets) {
        self.probes.learn(c, &other.probes);
    }

    /// Draws fewer pixels, or more again, from the next frame on: 1 is all that there is room for.
    pub fn set_scale(&mut self, part: f32) {
        self.size = self.room.map(|n| ((n as f32 * part.clamp(0.25, 1.0)) as u32).clamp(16, n));
    }

    pub(crate) fn unsharp(&mut self, gpu: &mut Gpu) -> Result<[Image; 2]> {
        if let Some(known) = self.unsharp {
            return Ok(known);
        }
        let [width, height] = self.output_size.map(|n| n.div_ceil(2));
        let desc = ImageDesc { width, height, format: Format::Rgba16f, ..Default::default() };
        let made = [gpu.image(&desc)?, gpu.image(&desc)?];
        self.unsharp = Some(made);
        Ok(made)
    }

    /// Forgets earlier frames, for a cut to another view.
    pub fn cut(&mut self) {
        self.probes.cut();
        self.frames = 0;
        self.last_eye = None;
        self.covers_known = false;
        self.fog_known = false;
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        let [a, b] = self.steady;
        self.lamps.iter().chain(self.lamps_calm.iter().flatten()).chain(&self.sun_seen).chain(&self.fog).chain(&self.mirror).chain(&self.moved).chain(self.unsharp.iter().flatten()).chain(self.gathered.iter().flatten()).for_each(|i| gpu.destroy_image(i));
        self.probes.destroy(gpu);
        self.kept.destroy(gpu);
        if let Some(plain) = self.plain {
            plain.destroy(gpu);
        }
        self.painted.pages.iter().flatten().for_each(|i| gpu.destroy_image(i));
        for image in [
            self.visible, self.depth, self.pyramid, self.color, self.normal, self.motion, self.glow, self.dark,
            self.light, self.air, a, b, self.topped, self.topped_depth, self.covers[0], self.covers[1], self.bloom, self.output,
        ] {
            gpu.destroy_image(&image);
        }
        gpu.destroy_buffer(&self.meter);
        gpu.destroy_buffer(&self.picked);
    }
}
