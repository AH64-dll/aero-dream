//! The plain way of drawing, for computers without a graphics card: the processor chooses and turns the triangles, and
//! one pass gives them all their light. There is no list of surfaces, no history and nothing that needs many looks at
//! its neighbours. `graphics.level` 5 asks for it, and 0 takes it if the processor does the drawing.
use crate::book::{How, Named};
use crate::camera::{Eye, Sight};
use crate::data::*;
use crate::draw::Renderer;
use crate::kept::Kept;
use crate::plain_air::{around, Around};
use crate::plain_shade::{Shades, Square};
use crate::plain_sky::PlainSky;
use crate::plain_turn::View;
use crate::plain_work::{Kind, Things, Work};
use crate::scene::{fog, light as light_of, Scene, Sun};
use crate::targets::Onto;
use crate::weather::Weather;
use crate::{Result, Targets};
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc, Pass, Target};
use aero_jobs::Pool;
use aero_math::{Frustum, Vec2, Vec3};

const LIGHT: &[Format] = &[Format::Rgba16f];
pub(crate) const DRAWINGS: [(Named<'static>, How); 7] = [
    (("plain", &["render/plain.vert", "render/plain.frag"], LIGHT), How::Solid),
    (("plain pictured", &["render/plain_pictured.vert", "render/plain_pictured.frag"], LIGHT), How::Solid),
    (("plain clear", &["render/plain_pictured.vert", "render/plain_clear.frag"], LIGHT), How::MixedInDepth),
    (("plain dark", &["render/plain_dark.vert"], &[]), How::Solid),
    (("plain owners", &["render/plain_owner.vert", "render/plain_owner.frag"], &[Format::Rg32u]), How::Solid),
    (("plain sky", &["render/plain_sky.vert", "render/plain_sky.frag"], LIGHT), How::Solid),
    (("plain finish", &["render/plain_finish.vert", "render/plain_finish.frag"], &[Format::Rgba8]), How::Over),
];
pub(crate) const COMPUTE: [&str; 2] = ["render/plain_clouds.comp", "render/plain_meter.comp"];

/// Whether the plain way uses this shader or drawing.
pub(crate) fn needs(name: &str) -> bool {
    const SHARED: [&str; 11] = ["render/cloud_noise.comp", "render/seen.comp", "render/seen_flat.comp", "render/seen_list.comp", "render/sky.comp", "render/half.comp", "flat in the world", "trails", "flames", "pictures on the screen", "words on the screen"];
    COMPUTE.contains(&name) || DRAWINGS.iter().any(|d| d.0 .0 == name) || SHARED.contains(&name)
}

/// What one view draws into.
pub(crate) struct Images {
    pub color: Image,
    pub depth: Image,
    pub shades: Shades,
    /// Whose each pixel is, from when somebody wants to know.
    pub owners: Option<Image>,
}

impl Images {
    fn new(gpu: &mut Gpu, [width, height]: [u32; 2]) -> Result<Images> {
        let mut image = |format| gpu.image(&ImageDesc { width, height, format, target: true, ..Default::default() });
        Ok(Images { color: image(Format::Rgba16f)?, depth: image(Format::Depth)?, shades: Shades::new(gpu)?, owners: None })
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        gpu.destroy_image(&self.color);
        gpu.destroy_image(&self.depth);
        self.shades.destroy(gpu);
        self.owners.iter().for_each(|i| gpu.destroy_image(i));
    }
}

/// What all views share.
pub(crate) struct Plain {
    pub pool: Pool,
    pub work: Work,
    pub painter: crate::paint::Painter,
    pub air: crate::paint_air::PaintAir,
    pub marks: crate::paint_marks::PaintMarks,
    sky: PlainSky,
    /// The light from everywhere, and what it was worked out from.
    around: Option<([f32; 9], Around)>,
    /// Triangles in the last picture, and in its shadows.
    pub triangles: [u32; 2],
    /// Milliseconds that the parts of the last picture took on the processor.
    pub times: Vec<(&'static str, f32)>,
}

impl Plain {
    /// Measures what `work` does.
    pub fn timed<T>(&mut self, name: &'static str, work: impl FnOnce(&mut Self) -> T) -> T {
        let start = std::time::Instant::now();
        let out = work(self);
        self.times.push((name, start.elapsed().as_secs_f32() * 1e3));
        out
    }
}

/// What both ways to fill the triangles begin with.
pub(crate) struct Given<'a> {
    pub things: &'a Things<'a>,
    /// For each of the first things, which stay from picture to picture, whether it moved lately, and whether what is
    /// still is another now.
    pub restless: &'a [u64],
    pub has_new: bool,
    pub sight: &'a Sight,
    pub matrix: aero_math::Mat4,
    pub sun: &'a Sun,
    pub sky: &'a aero_script::Sky,
    pub around: &'a Around,
    pub now: f64,
    pub seconds: f32,
}

/// Matches `Lit` in plain.glsl.
#[repr(C)]
#[derive(Clone, Copy)]
struct Lit {
    shade: Rows,
    still: Rows,
    eye: Vec3,
    bands: f32,
    sun: Vec3,
    open: f32,
    sun_color: Vec3,
    shade_off: f32,
    up: Vec3,
    fog: f32,
    side: Vec3,
    fog_thins: f32,
    down: Vec3,
    shade_map: u32,
    fog_own: Vec3,
    still_map: u32,
    fog_sun: Vec3,
    is_flat: f32,
    along_x: Vec3,
    along_z: Vec3,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PlainPush {
    frame: u64,
    lit: u64,
    corners: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MeterPush {
    frame: u64,
    meter: u64,
    color: u32,
    size: Vec2,
    seconds: f32,
    metered: f32,
    adapt: f32,
}

/// Matches plain_finish.glsl.
#[repr(C)]
#[derive(Clone, Copy)]
struct FinishPush {
    frame: u64,
    meter: u64,
    color: u32,
    depth: u32,
    glow: u32,
    size: Vec2,
    room: Vec2,
    output_size: Vec2,
    line: f32,
    ink: Vec3,
    flat: f32,
}

impl Plain {
    pub fn new(gpu: &mut Gpu) -> Result<Plain> {
        Ok(Plain { pool: Pool::for_this_machine(), work: Work::default(), painter: Default::default(), air: Default::default(), marks: Default::default(), sky: PlainSky::new(gpu)?, around: None, triangles: [0; 2], times: Vec::new() })
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.sky.destroy(gpu);
    }

    /// The light from everywhere. It is worked out again when the sun has moved by more than one sees.
    fn light(&mut self, sun: &Sun, tint: Vec3, much: f32, clouds: f32) -> Around {
        let from = [sun.way.x, sun.way.y, sun.way.z, bright_of(sun.color), sun.night, tint.x + tint.y * 3.0 + tint.z * 7.0, much, clouds, sun.day.y];
        match &self.around {
            Some((old, light)) if old.iter().zip(&from).all(|(a, b)| (a - b).abs() < 0.002) => *light,
            _ => {
                let light = around(sun, tint, much, clouds);
                self.around = Some((from, light));
                light
            }
        }
    }
}

pub(crate) fn bright_of(c: Vec3) -> f32 {
    crate::plain_air::bright(c)
}

/// How light that air sends on leans forwards or not. Matches `fog_sunny` in fog.glsl, a little evened out.
pub(crate) const FOG_SUN: f32 = 0.09;

impl Renderer {
    /// How many triangles the last picture had, and its shadows, if it was drawn in the plain way.
    pub fn plain_triangles(&self) -> [u32; 2] {
        self.plain.as_ref().map_or([0; 2], |p| p.triangles)
    }

    /// Whether the processor itself painted the last picture.
    pub fn paints(&self) -> bool {
        self.paints
    }

    /// Milliseconds that the parts of the last picture took on the processor, if it painted it.
    pub fn plain_times(&self) -> &[(&'static str, f32)] {
        self.plain.as_ref().map_or(&[], |p| &p.times)
    }

    /// What the plain way leaves out of this scene, for whoever wonders where it is.
    fn lacks(&self, scene: &Scene) -> Option<String> {
        let library = &self.library;
        let all = [
            (!scene.waters.is_empty(), "water"),
            (!scene.smokes.is_empty(), "smoke that fills rooms (use effect kind=smoke)"),
            (library.ground(|g| !g.squares.is_empty()), "terrain"),
            (library.plants(|p| !p.items.is_empty() || !p.grass.is_empty()), "plants of a terrain"),
            (library.soft(|s| !s.is_empty()), "cloth and ropes"),
        ];
        let names: Vec<&str> = all.iter().filter(|a| a.0).map(|a| a.1).collect();
        (!names.is_empty()).then(|| format!("graphics.level 5 (plain) doesn't draw {}. Level 1 does", names.join(", ")))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_plain(&mut self, c: &mut Commands, targets: &mut Targets, kept: &mut Kept, scene: &Scene, eye: &Eye, part: f32, seconds: f32) -> Result<()> {
        let mut plain = match self.plain.take() {
            Some(plain) => plain,
            None => Plain::new(c.gpu)?,
        };
        plain.times.clear();
        plain.times.push(("models", self.stocking));
        let done = self.draw_plainly(&mut plain, c, targets, kept, scene, eye, part, seconds);
        self.plain = Some(plain);
        done
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_plainly(&mut self, plain: &mut Plain, c: &mut Commands, targets: &mut Targets, kept: &mut Kept, scene: &Scene, eye: &Eye, part: f32, seconds: f32) -> Result<()> {
        if targets.last_eye.as_ref().is_some_and(|prev| eye.cuts_from(prev)) {
            targets.cut();
        }
        if targets.plain.is_none() && !self.paints {
            targets.plain = Some(Images::new(c.gpu, targets.room)?);
        }
        if let Some(images) = targets.plain.as_mut().filter(|i| self.tells_owners && i.owners.is_none()) {
            let [width, height] = targets.room;
            images.owners = Some(c.gpu.image(&ImageDesc { width, height, format: Format::Rg32u, target: true, ..Default::default() })?);
        }
        let of_pixels = |n: [u32; 2]| Vec2::new(n[0] as f32, n[1] as f32);
        let (size, output) = (of_pixels(targets.size), of_pixels(targets.output_size));
        let matrix = eye.matrix(size, Vec2::ZERO);
        let is_flat = eye.camera.flat > 0.0;

        // What there is to draw.
        plain.timed("follow", |_| kept.follow(self, scene, part, targets.frames == 0));
        let planes = Frustum::new(&matrix).planes.map(|p| p.normal.extend(-p.offset));
        let sight = Sight { eye: eye.place.position, detail: eye.detail(size) * if self.steps_down(scene) > 0 { 0.5 } else { 1.0 }, is_flat, near: eye.camera.near, planes, texel: None };
        plain.timed("lively", |p| self.add_lively(c, kept, scene, part, &sight, Vec3::ZERO, Some(&p.pool)))?;
        self.drawn.clone_from(&kept.owners);
        let sheets = if self.paints {
            self.troubles.extend(self.surfaces.follow(self.library.folder()));
            Vec::new()
        } else {
            self.sheets_on_card(c, scene)?
        };
        if self.paints {
            self.pictures.load(self.waits);
            self.troubles.append(&mut self.pictures.troubles);
        } else {
            self.textures.load(c, self.waits)?;
        }
        kept.refresh(self, scene);
        self.troubles.append(&mut self.textures.troubles);

        self.troubles.extend(self.lacks(scene));

        // Light.
        let now = scene.seconds + (part as f64 - 1.0) * scene.dt as f64;
        let sky = Weather::sky(&scene.sky);
        let sun = scene.sun(part);
        let rises = ((sun.way.y + 0.05) / 0.07).clamp(0.0, 1.0);
        let around = plain.light(&sun, sky.tint, scene.sky.light, sky.clouds);
        let lights = scene.lights(part);
        // A thing notes its lamps' numbers in one byte each.
        if lights.len() > 255 {
            self.troubles.push(format!("NOTE {} lamps shine at once, and this way of drawing knows 255: the last {} are dark", lights.len(), lights.len() - 255));
        }
        let look = &scene.look;

        let has_new = kept.has_new_still();
        let (instances, restless, materials, leans) = kept.plain();
        let things = Things { instances, leans, materials, lights: &lights, sheets: &sheets };
        if self.paints {
            let given = Given { things: &things, restless, has_new, sight: &sight, matrix, sun: &sun, sky: &sky, around: &around, now, seconds };
            return self.paint_picture(plain, c, targets, scene, eye, part, &given);
        }
        let images = targets.plain.as_mut().ok_or("no images")?;
        let squares = images.shades.draw(c, &self.book, &plain.pool, &mut plain.work, &things, restless, eye, &sun, has_new)?;
        plain.triangles[1] = squares.triangles;
        let view = View { matrix, size: [size.x, size.y] };
        let seen = plain.work.see(c, &plain.pool, &things, &sight, &view)?;
        plain.triangles[0] = seen.triangles;
        self.clusters = seen.triangles;

        let (fog_color, fog, fog_thins) = fog(&scene.sky);
        let to_map = |s: &Square| s.to_map();
        let lit = Lit {
            shade: to_map(&squares.moving),
            still: to_map(&squares.still),
            eye: eye.place.position,
            bands: look.bands,
            sun: sun.way,
            open: around.open,
            sun_color: sun.color * (rises / std::f32::consts::PI),
            shade_off: squares.still.texel * 1.4,
            up: around.up,
            fog: if is_flat { 0.0 } else { fog },
            side: around.side,
            fog_thins,
            down: around.down,
            shade_map: images.shades.moving.texture,
            fog_own: fog_color * (bright_of(around.up) * 1.5),
            still_map: images.shades.still.texture,
            fog_sun: fog_color * sun.color * (FOG_SUN * rises),
            is_flat: is_flat as u32 as f32,
            along_x: around.along_x,
            along_z: around.along_z,
        };
        let frame = FrameData {
            matrix,
            inverse_matrix: matrix.inverse(),
            steady: matrix,
            steady_before: if targets.frames == 0 { matrix } else { targets.before },
            eye: eye.place.position,
            near: eye.camera.near,
            sun: sun.way,
            sun_size: sun.size,
            sun_color: sun.color,
            sky_light: scene.sky.light,
            fog_color,
            fog,
            fog_thins,
            size,
            // Everything but words on the screen is drawn into the small picture.
            output_size: size,
            time: scene.seconds as f32,
            exposure: eye.camera.exposure,
            clouds: sky.clouds,
            number: targets.frames,
            flags: if targets.frames == 0 { FIRST_FRAME } else { 0 },
            images: crate::data::Images { visible: images.owners.map_or(0, |i| i.texture), depth: images.depth.texture, color: images.color.texture, sky: plain.sky.seen(), resolved: images.color.texture, ..Default::default() },
            look: LookData { bloom: look.bloom, contrast: look.contrast, saturation: look.saturation, warmth: look.warmth, vignette: look.vignette, grain: look.grain, fade: look.fade, flat_height: eye.camera.flat },
            meter: targets.meter.address,
            dice: self.dice.texture,
            sun_above: sun.above,
            day_sun: sun.day,
            night: sun.night,
            wind: scene.sky.wind,
            leaf_time: now as f32,
            ..FrameData::default()
        };
        let frame = c.data(&[frame])?;
        self.frame = frame;
        plain.sky.step(c, &self.book, frame, &sky, &sun, now, self.waits)?;

        // Things, the sky behind them, and what one sees through.
        let push = PlainPush { frame, lit: c.data(&[lit])?, corners: seen.vertices };
        let get = |name: &str| self.book.get(name);
        let (solid, pictured, clear, behind) = (get("plain")?, get("plain pictured")?, get("plain clear")?, get("plain sky")?);
        let area = Some([0, 0, targets.size[0], targets.size[1]]);
        c.barrier(Commands::ALL, Commands::RASTER);
        c.zone("things", |c| {
            c.begin(&Pass { colors: &[Target::clear(&images.color, [0.0, 0.0, 0.0, 1.0])], depth: Some(Target::clear(&images.depth, [0.0; 4])), area, ..Default::default() });
            for (kind, pipeline) in [(Kind::Solid, &solid), (Kind::Pictured, &pictured)] {
                let (first, count) = seen.runs[kind as usize];
                if count > 0 {
                    c.draw_indexed(pipeline, &push, &seen.corners, first, count);
                }
            }
            if !is_flat {
                c.draw(&behind, &push, 3, 1);
            }
            c.end();
            let (first, count) = seen.runs[Kind::Clear as usize];
            if count > 0 {
                c.begin(&Pass { colors: &[Target::keep(&images.color)], depth: Some(Target::keep(&images.depth)), depth_read_only: true, area, ..Default::default() });
                c.draw_indexed(&clear, &push, &seen.corners, first, count);
                c.end();
            }
        });
        c.barrier(Commands::RASTER, Commands::RASTER | Commands::COMPUTE);
        if let Some(owners) = images.owners.as_ref().filter(|_| self.tells_owners) {
            let tell = get("plain owners")?;
            c.begin(&Pass { colors: &[Target::clear_whole(owners, [0; 4])], depth: Some(Target::keep(&images.depth)), depth_read_only: true, area, ..Default::default() });
            for (first, count) in seen.runs.iter().take(2).filter(|r| r.1 > 0) {
                c.draw_indexed(&tell, &push, &seen.corners, *first, *count);
            }
            c.end();
            c.barrier(Commands::RASTER, Commands::RASTER | Commands::COMPUTE);
        }

        let has_splashes = self.effects.has_splashes(now, &self.library);
        let is_topped = !(scene.sprites.is_empty() && scene.words.is_empty() && self.tags.is_empty() && scene.effects.is_empty())
            || self.has_effects || has_splashes || self.library.trails(|t| !t.is_empty());
        self.has_effects = !scene.effects.is_empty() || has_splashes;
        if is_topped {
            let onto = Onto { image: images.color, size: targets.size, depth: images.depth.texture, color: images.color.texture, meter: targets.meter.address };
            self.draw_flat(c, &onto, scene, eye, part, matrix, (plain.sky.seen(), 0))?;
            c.barrier(Commands::RASTER, Commands::RASTER | Commands::COMPUTE);
        }

        let get = |name: &str| self.book.get(name);
        let ink = Vec3::new(light_of(look.line_color.x), light_of(look.line_color.y), light_of(look.line_color.z));
        let finish = FinishPush {
            frame,
            meter: targets.meter.address,
            color: images.color.texture,
            depth: images.depth.texture,
            glow: 0,
            size,
            room: of_pixels(targets.room),
            output_size: output,
            line: look.line * size.y / 1000.0,
            ink,
            flat: eye.camera.flat,
        };
        let (meter, over) = (get("render/plain_meter.comp")?, get("plain finish")?);
        c.zone("finish", |c| {
            let push = MeterPush { frame, meter: targets.meter.address, color: images.color.texture, size, seconds, metered: eye.camera.metered, adapt: eye.camera.adapt };
            c.dispatch(&meter, &push, [1, 1, 1]);
            c.barrier(Commands::COMPUTE, Commands::RASTER);
            c.begin(&Pass { colors: &[Target::keep(&targets.output)], ..Default::default() });
            c.draw(&over, &finish, 3, 1);
            c.end();
        });
        c.barrier(Commands::RASTER, Commands::ALL);
        self.draw_screen(c, targets)?;
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.draw(c, &self.book, targets)?;
        }
        c.barrier(Commands::ALL, Commands::ALL);
        targets.frames += 1;
        targets.last_eye = Some(*eye);
        targets.before = matrix;
        targets.size_before = targets.size;
        Ok(())
    }
}
