use crate::Result;
use aero_gpu::{Buffer, Format, Gpu, Image, ImageDesc, Memory};
use aero_math::Mat4;

/// The images of one view. The screen has its own, and so has each kind of picture, since they remember frames.
pub struct Targets {
    /// What is drawn, and what comes out.
    pub size: [u32; 2],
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
    pub steady: [Image; 2],
    /// The joined frames with sprites and particles on top.
    pub topped: Image,
    pub bloom: Image,
    /// The picture, ready to be shown.
    pub output: Image,
    pub meter: Buffer,
    /// Frames drawn so far.
    pub frames: u32,
    pub before: Mat4,
    /// Where each thing was in this view's last frame, by its index, with its generation.
    pub moved: Vec<(u32, crate::data::Rows)>,
}

fn levels(size: [u32; 2]) -> u32 {
    32 - size[0].max(size[1]).leading_zeros()
}

impl Targets {
    /// `scale` is how much of the output's width and height is really drawn.
    pub fn new(gpu: &mut Gpu, output_size: [u32; 2], scale: f32) -> Result<Targets> {
        let output_size = output_size.map(|n| n.clamp(16, 8192));
        let size = output_size.map(|n| ((n as f32 * scale.clamp(0.25, 1.0)).round() as u32).max(16));
        let [width, height] = size;
        let base = ImageDesc { width, height, ..Default::default() };
        let mut image = |format, target| gpu.image(&ImageDesc { format, target, ..base });
        let (visible, depth) = (image(Format::Rg32u, true)?, image(Format::Depth, true)?);
        let (color, normal) = (image(Format::Rgba8, false)?, image(Format::Rgba16f, false)?);
        let (motion, glow) = (image(Format::Rg16f, false)?, image(Format::Rgba16f, false)?);
        let (dark, light) = (image(Format::R8, false)?, image(Format::Rgba16f, false)?);
        let half = size.map(|n| n.div_ceil(2).next_power_of_two());
        let pyramid = gpu.image(&ImageDesc { width: half[0], height: half[1], mips: levels(half), format: Format::R32f, ..base })?;
        let [width, height] = output_size;
        let full = ImageDesc { width, height, ..Default::default() };
        let steady = [
            gpu.image(&ImageDesc { format: Format::Rgba16f, ..full })?,
            gpu.image(&ImageDesc { format: Format::Rgba16f, ..full })?,
        ];
        let topped = gpu.image(&ImageDesc { format: Format::Rgba16f, target: true, ..full })?;
        let small = output_size.map(|n| n.div_ceil(2));
        let bloom = gpu.image(&ImageDesc {
            width: small[0],
            height: small[1],
            mips: levels(small).min(7),
            format: Format::Rgba16f,
            ..Default::default()
        })?;
        let output = gpu.image(&ImageDesc { target: true, ..full })?;
        let meter = gpu.buffer(16, Memory::Gpu)?;
        Ok(Targets {
            size,
            output_size,
            visible,
            depth,
            pyramid,
            color,
            normal,
            motion,
            glow,
            dark,
            light,
            steady,
            topped,
            bloom,
            output,
            meter,
            frames: 0,
            before: Mat4::IDENTITY,
            moved: Vec::new(),
        })
    }

    /// Forgets earlier frames, for a cut to another view.
    pub fn cut(&mut self) {
        self.frames = 0;
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        let [a, b] = self.steady;
        for image in [
            self.visible, self.depth, self.pyramid, self.color, self.normal, self.motion, self.glow, self.dark,
            self.light, a, b, self.topped, self.bloom, self.output,
        ] {
            gpu.destroy_image(&image);
        }
        gpu.destroy_buffer(&self.meter);
    }
}
