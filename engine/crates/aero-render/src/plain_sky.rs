//! The sky of the plain way: clear air in a tiny image, and painted clouds in front in a small one, some rows of it in
//! each picture.
use crate::book::Book;
use crate::scene::Sun;
use crate::Result;
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};
use aero_math::{Vec2, Vec3};
use aero_script::components::Sky;

const CLEAR: [u32; 2] = [128, 64];
const WHOLE: [u32; 2] = [768, 384];
/// So many pictures it takes to paint all of it again.
const PARTS: u32 = 24;
/// Kilometres for each metre that the wind goes on the ground.
const HIGH_WIND: f32 = 0.003;

#[repr(C)]
#[derive(Clone, Copy)]
struct AirPush {
    frame: u64,
    to: u32,
    size: [u32; 2],
    none: u32,
    tint: Vec3,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CloudPush {
    frame: u64,
    clear: u32,
    to: u32,
    size: [u32; 2],
    first: u32,
    rows: u32,
    drift: Vec2,
    cover: f32,
    shade: f32,
}

/// What it was painted from.
#[derive(Clone, Copy, PartialEq)]
struct Made {
    sun: Vec3,
    color: Vec3,
    tint: Vec3,
    clouds: f32,
    seed: u32,
}

pub(crate) struct PlainSky {
    clear: Image,
    seen: Image,
    drift: Vec2,
    seconds: Option<f64>,
    made: Option<Made>,
    turn: u32,
}

impl PlainSky {
    pub fn new(gpu: &mut Gpu) -> Result<PlainSky> {
        let mut image = |[width, height]: [u32; 2], mips| gpu.image(&ImageDesc { width, height, mips, format: Format::Rgba16f, ..Default::default() });
        Ok(PlainSky { clear: image(CLEAR, 1)?, seen: image(WHOLE, 9)?, drift: Vec2::ZERO, seconds: None, made: None, turn: 0 })
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        gpu.destroy_image(&self.clear);
        gpu.destroy_image(&self.seen);
    }

    pub fn seen(&self) -> u32 {
        self.seen.texture
    }

    /// `is_shot` says that somebody waits for a picture that must not depend on earlier ones.
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, c: &mut Commands, book: &Book, frame: u64, sky: &Sky, sun: &Sun, seconds: f64, is_shot: bool) -> Result<()> {
        let passed = self.seconds.map_or(0.0, |s| seconds - s);
        if (0.0..1.0).contains(&passed) {
            self.drift += Vec2::new(sky.wind.x, sky.wind.z) * (passed as f32 * HIGH_WIND);
        }
        self.seconds = Some(seconds);
        let made = Made { sun: sun.way, color: sun.color, tint: sky.tint, clouds: sky.clouds, seed: sky.seed };
        let is_other = |old: &Made| {
            old.sun.dot(made.sun) < 0.9995 || (old.color - made.color).length() > 0.05 * made.color.length() || old.tint != made.tint || (old.clouds - made.clouds).abs() > 0.03 || old.seed != made.seed
        };
        let is_new = self.made.as_ref().is_none_or(is_other);
        if !is_new && (is_shot || self.turn == 0 && sky.clouds <= 0.0) {
            return Ok(());
        }
        let elsewhere = Vec2::new(73.1, -44.7) * (sky.seed % 1000) as f32;
        let push = |first, rows, sky_of: &PlainSky| CloudPush {
            frame, clear: sky_of.clear.texture, to: sky_of.seen.storage, size: WHOLE, first, rows,
            drift: sky_of.drift + elsewhere, cover: sky.clouds, shade: sky.shade,
        };
        let (paint, half) = (book.get("render/plain_clouds.comp")?, book.get("render/half.comp")?);
        let (from, to) = (Commands::COMPUTE, Commands::COMPUTE);
        if is_new {
            let air = book.get("render/sky.comp")?;
            c.zone("sky", |c| {
                c.dispatch(&air, &AirPush { frame, to: self.clear.storage, size: CLEAR, none: 0, tint: sky.tint }, [CLEAR[0] / 8, CLEAR[1] / 8, 1]);
                c.barrier(from, to);
                c.dispatch(&paint, &push(0, WHOLE[1], self), [WHOLE[0] / 8, WHOLE[1] / 8, 1]);
                crate::draw::smaller(c, &half, &self.seen, true, 3e4, (5, 0.0));
            });
            (self.made, self.turn) = (Some(made), 0);
        } else {
            let rows = WHOLE[1] / PARTS;
            let part = self.turn % PARTS;
            c.zone("sky", |c| c.dispatch(&paint, &push(part * rows, rows, self), [WHOLE[0] / 8, rows / 8, 1]));
            self.turn = (self.turn + 1) % PARTS;
        }
        c.barrier(from, Commands::RASTER | Commands::COMPUTE);
        Ok(())
    }
}
