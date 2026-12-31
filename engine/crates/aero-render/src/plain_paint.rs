//! One picture of the plain way that the processor paints itself. The driver only gets the finished bytes, and puts words
//! and the interface on top.
use crate::camera::Eye;
use crate::data::{FrameData, Images, LightData};
use crate::draw::Renderer;
use crate::flat::{collect, tags, Flat, Flats, Loaded, LETTER, PAINTED};
use crate::paint::{tiles, Scenery};
use crate::paint_fill::Pages;
use crate::paint_glow::Glow;
use crate::paint_light::{Lamp, Lights};
use crate::paint_marks::PaintMarks;
use crate::paint_shade::PaintShades;
use crate::paint_sheets::{of_bands, of_flats, Sheet};
use crate::paint_smooth::smooth;
use crate::paint_tone::{exposed, Tone};
use crate::plain::{bright_of, Given, Plain, FOG_SUN};
use crate::plain_turn::View;
use crate::scene::{fog, light as light_of, Scene};
use crate::{Result, Targets};
use aero_assets::PictureFile;
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc, Slice};
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3, Vec4};

/// What a view keeps from picture to picture.
#[derive(Default)]
pub(crate) struct Remembered {
    shades: PaintShades,
    glow: Glow,
    /// The logarithm of the light that eyes are used to, once there was a picture.
    light: Option<f32>,
    /// Whose each pixel is, and depth, for those who ask what is seen.
    pub pages: Option<[Image; 2]>,
}

/// What a sunny day measures. A camera that doesn't follow the light always sees this. Matches meter.comp.glsl.
const SUNNY: f32 = 3.0;
/// Lamps with numbers that fit into a byte.
const LAMPS: usize = 255;

impl Remembered {
    /// Eyes get used to what the last picture showed.
    fn adapt(&mut self, seen: f32, night: f32, eye: &Eye, seconds: f32) {
        let step = ((-2.5 - seen) / 4.0).clamp(0.0, 1.0);
        let seen = seen + 0.35 + night * 1.3 * step * step * (3.0 - 2.0 * step);
        let light = SUNNY + (seen - SUNNY) * eye.camera.metered;
        self.light = Some(match self.light {
            Some(old) => old + (light - old) * (1.0 - (-seconds * eye.camera.adapt * if light > old { 3.0 } else { 1.2 }).exp()),
            None => light,
        });
    }

    fn told(&mut self, gpu: &mut Gpu, [width, height]: [u32; 2]) -> Result<[Image; 2]> {
        if let Some(pages) = self.pages {
            return Ok(pages);
        }
        let mut page = |format| gpu.image(&ImageDesc { width, height, format, ..Default::default() });
        let pages = [page(Format::Rg32u)?, page(Format::R32f)?];
        self.pages = Some(pages);
        Ok(pages)
    }
}

fn lamp_of(l: &LightData) -> Lamp {
    Lamp {
        at: l.position.to_array(),
        forward: l.forward.to_array(),
        color: (l.color * std::f32::consts::FRAC_1_PI).to_array(),
        reach: l.reach,
        cone: l.cone,
        nearest: l.size * l.size + 1e-4,
    }
}

impl Renderer {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_picture(&mut self, plain: &mut Plain, c: &mut Commands, targets: &mut Targets, scene: &Scene, eye: &Eye, part: f32, g: &Given) -> Result<()> {
        let (sun, look, is_flat) = (g.sun, &scene.look, eye.camera.flat > 0.0);
        let [w, h] = targets.size;
        let size = [w as f32, h as f32];
        if targets.frames == 0 {
            (targets.painted.light, targets.painted.glow) = (None, Glow::default());
        }
        targets.painted.glow.much = look.bloom * 0.9;
        let told = if self.tells_owners { Some(targets.painted.told(c.gpu, targets.room)?) } else { None };
        // One is written while the last one is looked at.
        let last = std::mem::take(&mut targets.painted.glow);
        let memory = &mut targets.painted;
        let less = self.steps_down(scene);
        memory.shades.is_coarse = less > 0;
        plain.air.is_fewer = less > 1;
        plain.triangles[1] = plain.timed("shadows", |p| memory.shades.draw(&p.pool, &mut p.work, g.things, g.restless, eye, sun, g.has_new, self.waits));
        plain.timed("sky", |p| p.painter.sky.step(&p.pool, g.sky, sun, g.now, self.waits));
        let view = View { matrix: g.matrix, size };

        let [still, moving] = memory.shades.maps();
        let rises = ((sun.way.y + 0.05) / 0.07).clamp(0.0, 1.0);
        let (fog_color, thick, fog_thins) = fog(&scene.sky);
        let lights = Lights {
            eye: eye.place.position.to_array(),
            bands: look.bands,
            sun: sun.way.to_array(),
            open: g.around.open,
            sun_color: (sun.color * (rises / std::f32::consts::PI)).to_array(),
            shade_off: memory.shades.texel() * 0.8,
            up: g.around.up.to_array(),
            side: g.around.side.to_array(),
            down: g.around.down.to_array(),
            along_x: g.around.along_x.to_array(),
            along_z: g.around.along_z.to_array(),
            fog: if is_flat { 0.0 } else { thick },
            fog_thins,
            fog_own: (fog_color * (bright_of(g.around.up) * 1.5)).to_array(),
            fog_sun: (fog_color * sun.color * (FOG_SUN * rises)).to_array(),
            still,
            moving,
        };
        // The first picture is as bright as an open place in this light would be, until there is one to look at.
        let guess = (g.around.open * 0.18).max(1e-4).log2();
        let bright = exposed(memory.light.unwrap_or(SUNNY + (guess - SUNNY) * eye.camera.metered), eye.camera.exposure);

        let mut marks = std::mem::take(&mut plain.marks);
        plain.timed("marks", |p| self.find_marks(&p.pool, scene, &view, part, &mut marks));
        plain.timed("particles", |p| {
            p.air.step(&p.pool, scene, &self.library, eye, part);
            p.air.show(&view, eye, &lights, bright, tiles([w as usize, h as usize]));
        });
        let sheets = plain.timed("pictures", |_| self.find_sheets(c, scene, eye, part, &view, &lights, &g.things.lights))?;
        plain.triangles[0] = plain.timed("triangles", |p| p.painter.prepare(&p.pool, g.things, p.work.seen_items(g.things, g.sight), &sheets, &view));
        self.clusters = plain.triangles[0];

        let back = g.matrix.inverse();
        let far = |x: f32, y: f32| {
            let p = back * Vec4::new((x + 0.5) / size[0] * 2.0 - 1.0, (y + 0.5) / size[1] * 2.0 - 1.0, 1e-4, 1.0);
            p.xyz() / p.w - eye.place.position
        };
        // They all lie on one plane, so that three of them give the others.
        let (from, right, down) = (far(0.0, 0.0), far(size[0], 0.0), far(0.0, size[1]));
        let warm = if look.warmth > 0.0 { Vec3::new(1.12, 1.0, 0.82) } else { Vec3::new(0.86, 0.98, 1.16) };
        let ink = Vec3::new(light_of(look.line_color.x), light_of(look.line_color.y), light_of(look.line_color.z));
        let lamps: Vec<Lamp> = g.things.lights.iter().take(LAMPS).map(lamp_of).collect();
        let mut glow = Glow::new(last.much);
        let scenery = Scenery {
            size: [w as usize, h as usize],
            steps: lights.steps(),
            lights,
            lamps: &lamps,
            tone: Tone {
                bright: (Vec3::ONE.lerp(warm, look.warmth.abs()) * bright).to_array(),
                contrast: look.contrast,
                saturation: look.saturation,
                vignette: look.vignette,
                fade: look.fade,
                grain: look.grain,
                number: targets.frames,
                size,
            },
            sky: (!is_flat).then_some(&plain.painter.sky),
            air: (!plain.air.is_empty()).then_some(&plain.air),
            glow: last.is_seen([w as usize, h as usize]).then_some(&last),
            pages: &self.pages.known,
            surfaces: self.surfaces.some().filter(|_| scene.graphics.is_none_or(|g| g.surfaces != 0)).unwrap_or_default(),
            ways: [from, (right - from) / size[0], (down - from) / size[1]],
            near: eye.camera.near,
            line: look.line * size[1] / 1000.0,
            ink: ink.to_array(),
            sun_edge: if sun.night > 0.0 { 2.0 } else { sun.size.max(0.004).cos() },
            sky_light: scene.sky.light,
        };
        let pixels = w as u64 * h as u64;
        let (colors, mixes) = (c.room(pixels * 4)?, c.room(pixels)?);
        let more = if told.is_some() { Some([c.room(pixels * 8)?, c.room(pixels * 4)?]) } else { None };
        let start = std::time::Instant::now();
        let pages = Pages { colors: &colors, mixes: &mixes, owners: more.as_ref().map(|m| &m[0]), depth: more.as_ref().map(|m| &m[1]) };
        let seen = plain.painter.paint(&plain.pool, &scenery, &self.pictures.known, &marks.all, &pages, &mut glow);
        plain.times.push(("paint", start.elapsed().as_secs_f32() * 1e3));
        plain.marks = marks;
        targets.painted.glow = glow;
        targets.painted.adapt(seen, sun.night, eye, g.seconds);

        let painted = colors;
        let colors = c.room(pixels * 4)?;
        plain.timed("smooth", |p| smooth(&p.pool, &painted, &mixes, &colors, [w as usize, h as usize]));
        if targets.size == targets.output_size {
            c.copy_to_image(&colors, &targets.output, targets.size);
        } else {
            let whole = targets.output_size;
            let large = c.room(whole[0] as u64 * whole[1] as u64 * 4)?;
            plain.timed("enlarge", |p| enlarge(&p.pool, &colors, targets.size, &large, whole));
            c.copy_to_image(&large, &targets.output, whole);
        }
        if let (Some(told), Some(more)) = (&told, &more) {
            c.copy_to_image(&more[0], &told[0], targets.size);
            c.copy_to_image(&more[1], &told[1], targets.size);
        }
        c.barrier(Commands::COPY, Commands::ALL);
        let output = targets.output_size.map(|n| n as f32);
        let frame = FrameData {
            matrix: g.matrix,
            inverse_matrix: back,
            steady: g.matrix,
            steady_before: g.matrix,
            eye: eye.place.position,
            near: eye.camera.near,
            size: Vec2::from_array(size),
            output_size: Vec2::from_array(output),
            exposure: eye.camera.exposure,
            number: targets.frames,
            images: Images { visible: told.map_or(0, |t| t[0].texture), depth: told.map_or(0, |t| t[1].texture), ..Default::default() },
            meter: targets.meter.address,
            ..FrameData::default()
        };
        self.frame = c.data(&[frame])?;
        plain.timed("screen", |_| -> Result<()> {
            self.draw_screen(c, targets)?;
            self.overlay.as_mut().map_or(Ok(()), |overlay| overlay.draw(c, &self.book, targets))
        })?;
        c.barrier(Commands::ALL, Commands::ALL);
        targets.frames += 1;
        targets.last_eye = Some(*eye);
        targets.before = g.matrix;
        targets.size_before = targets.size;
        Ok(())
    }

    fn find_marks(&mut self, pool: &Pool, scene: &Scene, view: &View, part: f32, marks: &mut PaintMarks) {
        let films = self.library.with_dust(<[_]>::to_vec);
        let (library, pictures) = (&self.library, &mut self.pictures);
        let image = |name: &str| {
            let number = pictures.number(&PictureFile::Ready(library.find(name)?));
            pictures.known.get(&number).cloned()
        };
        marks.collect(pool, scene, &films, view, part, image, &mut self.troubles);
    }

    /// Pictures, words and bands in the world, and those on the screen into `self.flats`.
    #[allow(clippy::too_many_arguments)]
    fn find_sheets(&mut self, c: &mut Commands, scene: &Scene, eye: &Eye, part: f32, view: &View, lights: &Lights, lamps: &[LightData]) -> Result<Vec<Sheet>> {
        let mut out = Vec::new();
        let mut knots = Vec::new();
        let bands = self.library.trails(|t| t.collect(scene, eye, part, &mut knots));
        of_bands(&bands, &knots, eye, view, &mut out);
        self.gather(c, scene, eye, part, &[], Vec2::from_array(view.size))?;
        let Flats { all, screen, .. } = &self.flats;
        let world = &all[..*screen as usize];
        if world.is_empty() {
            return Ok(out);
        }
        if world.iter().any(|f| f.how & LETTER != 0) {
            self.pages.follow(&self.letters);
        }
        // The card's numbers of pictures, and the painter's.
        let mut numbers: Vec<(u32, u32)> = vec![(self.white.texture, 0)];
        for name in scene.pictures.iter().filter(|n| !n.is_empty() && !n.starts_with(crate::scene::PANEL)) {
            let (Ok(on_card), Some(path)) = (self.maps.image(c, &self.library, name), self.library.find(name)) else { continue };
            numbers.push((on_card.texture, self.pictures.number(&PictureFile::Ready(path))));
        }
        self.pictures.load(self.waits);
        for name in scene.pictures.iter().filter(|n| !n.is_empty()) {
            let Some(path) = self.library.find(name) else { continue };
            let number = self.pictures.number(&PictureFile::Ready(path));
            if let Some(known) = self.maps.image(c, &self.library, name).ok().and_then(|i| numbers.iter_mut().find(|n| n.0 == i.texture)) {
                known.1 = number;
            }
        }
        let (letters, white) = (&self.letters, self.white.texture);
        let image = |f: &Flat| match () {
            _ if f.how & PAINTED != 0 => None,
            _ if f.how & LETTER != 0 => letters.page_of(f.image),
            _ if f.image == white => Some(0),
            _ => numbers.iter().find(|n| n.0 == f.image).map(|n| n.1).filter(|n| *n > 0),
        };
        of_flats(world, image, lights, lamps, eye, view, &mut out);
        Ok(out)
    }

    /// Lists pictures and words for `draw_flat` and `draw_screen`, with `effects` between them.
    pub(crate) fn gather(&mut self, c: &mut Commands, scene: &Scene, eye: &Eye, part: f32, effects: &[(f32, u32)], size: Vec2) -> Result<()> {
        if let Some(overlay) = &mut self.overlay {
            overlay.draw_panels(c)?;
        }
        self.letters.use_game_dir(c, self.library.folder().as_deref())?;
        self.letters.learn(scene.words.iter().map(|w| w.font.as_str()), &self.library, &mut self.troubles);
        let mut images = Vec::with_capacity(scene.pictures.len());
        for name in &scene.pictures {
            let nothing = Loaded { texture: self.white.texture, size: [1, 1] };
            images.push(if name.is_empty() {
                nothing
            } else if let Some(entity) = name.strip_prefix(crate::scene::PANEL) {
                let unpainted = Loaded { size: [0, 0], ..nothing };
                self.overlay.as_ref().zip(entity.parse().ok()).and_then(|(o, e)| o.panel(e)).unwrap_or(unpainted)
            } else {
                self.maps.image(c, &self.library, name).unwrap_or_else(|e| {
                    self.troubles.push(e);
                    nothing
                })
            });
        }
        if !self.waits {
            // Drain finished background glyphs before collecting so they show one frame earlier.
            self.letters.sync(c, false)?;
            self.flats = collect(scene, &mut self.letters, &images, effects, eye, part, size.x / size.y);
            tags(&self.tags, &mut self.letters, &mut self.flats.all, size);
        } else {
            for is_again in [false, true] {
                self.flats = collect(scene, &mut self.letters, &images, effects, eye, part, size.x / size.y);
                tags(&self.tags, &mut self.letters, &mut self.flats.all, size);
                // Letters that were asked for just now get their places. A shot waits for them.
                if is_again || !self.letters.sync(c, true)? {
                    break;
                }
            }
        }
        self.flat_list = c.data(&self.flats.all)?;
        Ok(())
    }
}

/// Makes a finished picture larger: pixels are mixed only near their borders, so that it stays crisp.
fn enlarge(pool: &Pool, from: &Slice, [w, h]: [u32; 2], to: &Slice, [wide, high]: [u32; 2]) {
    let on = |i: u32, small: u32, large: u32| {
        let ratio = large as f32 / small as f32;
        let v = ((i as f32 + 0.5) / ratio - 0.5).clamp(0.0, (small - 1) as f32);
        let crisp = ((v.fract() - 0.5) * (0.5 + 0.5 * ratio).min(2.0) + 0.5).clamp(0.0, 1.0);
        (v as usize, (v as usize + 1).min(small as usize - 1), (crisp * 256.0) as u32)
    };
    let columns: Vec<(usize, usize, u32)> = (0..wide).map(|x| on(x, w, wide)).collect();
    pool.run(high as usize, 16, &|rows| {
        let (mut line, mut above, mut below) = (vec![0u32; wide as usize], vec![0u32; w as usize], vec![0u32; w as usize]);
        for y in rows {
            let (a, b, down) = on(y as u32, h, high);
            from.read(a as u64 * w as u64 * 4, &mut above);
            from.read(b as u64 * w as u64 * 4, &mut below);
            for (out, (l, r, right)) in line.iter_mut().zip(&columns) {
                *out = mixed(mixed(above[*l], above[*r], *right), mixed(below[*l], below[*r], *right), down);
            }
            to.write(y as u64 * wide as u64 * 4, &line);
        }
    });
}

/// Four bytes at once, `part` of 256 from `a` to `b`.
#[inline(always)]
pub(crate) fn mixed(a: u32, b: u32, part: u32) -> u32 {
    const HALF: u32 = 0x00ff_00ff;
    let one = |a: u32, b: u32| ((a * (256 - part) + b * part + 0x0080_0080) >> 8) & HALF;
    one(a & HALF, b & HALF) | one(a >> 8 & HALF, b >> 8 & HALF) << 8
}

#[cfg(test)]
#[path = "plain_paint_tests.rs"]
mod tests;
