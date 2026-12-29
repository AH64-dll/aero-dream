//! The sky that everything sees: clear air in a small image, with clouds in front in a large one.
use crate::book::Book;
use crate::Result;
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};
use aero_math::{Vec2, Vec3};
use aero_script::components::Sky;


/// From this level on the sky is only light, not something to see.
const LIGHT_LEVEL: u32 = 5;
const CLEAR: [u32; 2] = [256, 128];
const WHOLE: [u32; 2] = [2048, 1024];
const NOISE: u32 = 64;
/// Matches SHADE_SIZE in frame.glsl.
const SHADE: u32 = 256;
/// How much faster the wind is up there.
const HIGH_WIND: f32 = 3.0;

#[repr(C)]
#[derive(Clone, Copy)]
struct Clouds {
    drift: Vec2,
    cover: f32,
    noise: u32,
    towers: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AirPush {
    frame: u64,
    to: u32,
    size: [u32; 2],
    none: u32,
    tint: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SeenPush {
    frame: u64,
    clouds: Clouds,
    clear: u32,
    to: u32,
    size: [u32; 2],
    turn: u32,
    whole: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ShadePush {
    frame: u64,
    clouds: Clouds,
    to: u32,
    turn: u32,
    whole: u32,
    dark: f32,
    middle: Vec2,
}

/// What the picture of the sky was drawn from.
#[derive(Clone, Copy, PartialEq)]
struct Made {
    sun: Vec3,
    color: Vec3,
    clouds: f32,
    shade: f32,
    towers: f32,
    seed: u32,
    tint: Vec3,
    eye: Vec3,
}

impl Made {
    /// Whether it is another sky, and not the same one a moment later.
    fn is_far_from(&self, other: &Made) -> bool {
        let lights = (self.color - other.color).length() > 0.05 * self.color.length().max(other.color.length());
        let moves = (self.eye - other.eye).length() > 300.0;
        self.sun.dot(other.sun) < 0.9998 || lights || moves || (self.clouds - other.clouds).abs() > 0.03 || (self.shade - other.shade).abs() > 0.1
            || self.towers != other.towers || self.seed != other.seed || self.tint != other.tint
    }
}

pub struct Skies {
    clear: Image,
    seen: Image,
    noise: Image,
    shade: Image,
    drift: Vec2,
    seconds: Option<f64>,
    made: Option<Made>,
    /// Frames since it was drawn as a whole.
    turn: u32,
    /// Pictures since a part of it was drawn.
    rested: u32,
    has_noise: bool,
}

impl Skies {
    pub fn new(gpu: &mut Gpu) -> Result<Skies> {
        let mut image = |width, height, depth, mips, format| gpu.image(&ImageDesc { width, height, depth, mips, format, ..Default::default() });
        Ok(Skies {
            clear: image(CLEAR[0], CLEAR[1], 1, 1, Format::Rgba16f)?,
            seen: image(WHOLE[0], WHOLE[1], 1, 10, Format::Rgba16f)?,
            noise: image(NOISE, NOISE, NOISE, 1, Format::Rgba16f)?,
            shade: image(SHADE, SHADE, 1, 1, Format::R16f)?,
            drift: Vec2::ZERO,
            seconds: None,
            made: None,
            turn: 0,
            rested: 0,
            has_noise: false,
        })
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        for image in [self.clear, self.seen, self.noise, self.shade] {
            gpu.destroy_image(&image);
        }
    }

    pub fn seen(&self) -> u32 {
        self.seen.texture
    }

    /// The map of shadows of clouds, or 0.
    pub fn shade(&self, sky: &Sky) -> u32 {
        if sky.clouds > 0.0 && sky.shade > 0.0 { self.shade.texture } else { 0 }
    }

    /// The volume of noise that clouds and flames are made from.
    pub fn noise(&mut self, c: &mut Commands, book: &Book) -> Result<u32> {
        if !self.has_noise {
            self.has_noise = true;
            c.dispatch(&book.get("render/cloud_noise.comp")?, &[self.noise.storage, NOISE], [NOISE / 4; 3]);
            c.barrier(Commands::COMPUTE, Commands::COMPUTE | Commands::RASTER);
        }
        Ok(self.noise.texture)
    }

    // A fresh exposure cannot depend on which fraction of a previous
    // camera's environment map was last updated. Rebuild it at the seek time.
    pub(crate) fn seek(&mut self) {
        self.seconds = None;
        self.made = None;
        self.drift = Vec2::ZERO;
        self.turn = 0;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, c: &mut Commands, book: &Book, frame: u64, sky: &Sky, sun: (Vec3, Vec3), eye: Vec3, seconds: f64, rests: bool) -> Result<()> {
        let passed = self.seconds.map_or(seconds, |s| seconds - s);
        // After a load or a jump the clouds stay where they are.
        if self.seconds.is_none() || (0.0..1.0).contains(&passed) {
            self.drift += Vec2::new(sky.wind.x, sky.wind.z) * (passed as f32 * HIGH_WIND);
        }
        self.seconds = Some(seconds);
        let made = Made { sun: sun.0, color: sun.1, clouds: sky.clouds, shade: sky.shade, towers: sky.towers, seed: sky.seed, tint: sky.tint, eye };
        // Another sky is drawn at once, but not in every frame if it goes on changing.
        let is_new = self.made.is_none_or(|m| made.is_far_from(&m));
        let whole = if is_new && (self.made.is_none() || self.turn >= 16) { 2 } else { 0 };
        // On weak cards a part of it in every third picture.
        self.rested += 1;
        if rests && whole == 0 && self.rested < 3 {
            return Ok(());
        }
        self.rested = 0;
        if whole > 0 {
            self.turn = 0;
        }
        if whole > 0 || self.turn % 16 == 0 {
            self.made = Some(made);
        }
        let turn = self.turn;
        self.turn = self.turn.wrapping_add(1).max(1);

        let (from, to) = (Commands::COMPUTE, Commands::COMPUTE);
        let groups = |size: [u32; 2]| if whole > 0 { [size[0].div_ceil(8), size[1].div_ceil(8), 1] } else { [size[0].div_ceil(32), size[1].div_ceil(32), 1] };
        self.noise(c, book)?;
        let clear = book.get("render/sky.comp")?;
        c.dispatch(&clear, &AirPush { frame, to: self.clear.storage, size: CLEAR, none: 0, tint: [sky.tint.x, sky.tint.y, sky.tint.z, 0.0] }, [CLEAR[0] / 8, CLEAR[1] / 8, 1]);
        c.barrier(from, to);
        // The noise repeats after 41, 6.1 and 0.87 km; this is a whole number of the first two, nearly.
        let elsewhere = Vec2::new(7310.0, -4470.0) * (sky.seed % 1000) as f32;
        let clouds = Clouds { drift: self.drift + elsewhere, cover: sky.clouds, noise: self.noise.texture, towers: sky.towers };
        let push = SeenPush { frame, clouds, clear: self.clear.texture, to: self.seen.storage, size: WHOLE, turn, whole };
        c.dispatch(&book.get("render/clouds.comp")?, &push, groups(WHOLE));
        if self.shade(sky) != 0 {
            let push = ShadePush { frame, clouds, to: self.shade.storage, turn, whole, dark: sky.shade, middle: Vec2::new(eye.x, eye.z) };
            c.dispatch(&book.get("render/cloud_shade.comp")?, &push, groups([SHADE; 2]));
        }
        // Smaller levels only give soft light, so one in each frame is enough.
        let half = book.get("render/half.comp")?;
        // A sky that is painted bluer than real ones would make every shade blue, and leaves in it black.
        let (least, most) = (sky.tint.x.min(sky.tint.y).min(sky.tint.z), sky.tint.x.max(sky.tint.y).max(sky.tint.z));
        let grey = (LIGHT_LEVEL, 1.0 - (least / most.max(1e-3)).max(0.0).sqrt().max(0.3));
        if whole > 0 {
            crate::draw::smaller(c, &half, &self.seen, true, 3e4, grey);
        } else {
            let level = 1 + turn % (self.seen.desc.mips - 1);
            c.barrier(from, to);
            crate::draw::smaller_one(c, &half, &self.seen, level, true, 3e4, grey);
        }
        Ok(())
    }
}
