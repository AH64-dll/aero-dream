//! Pictures and words, in the world and on the screen. Matches `shaders/render/flat.glsl`.
use crate::scene::{Scene, Words};
use crate::{Eye, Result};
use aero_assets::{load_font_chain, DynamicSdfFont};
use aero_gpu::{Format, Gpu, Image, ImageDesc};
use aero_math::{Vec2, Vec3, Vec4};
use aero_world::Entity;
use std::path::{Path, PathBuf};
use std::time::Duration;

const ON_SCREEN: u32 = 1;
pub(crate) const LETTER: u32 = 2;
const SHARP: u32 = 4;
pub(crate) const LIT: u32 = 8;
/// The lower right corner is moved by `edge`.
const BENT: u32 = 16;
/// Its colours are those of the screen already, and multiplied by how solid they are.
pub(crate) const PAINTED: u32 = 32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Flat {
    pub corner: Vec3,
    pub image: u32,
    pub across: Vec3,
    pub how: u32,
    pub down: Vec3,
    pub soft: f32,
    pub uv: Vec4,
    pub color: Vec4,
    pub edge: Vec4,
}

/// Where one whole sprite or label is, to find out how much of it a player sees.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Patch {
    corner: Vec3,
    how: u32,
    across: Vec3,
    pub number: u32,
    down: Vec3,
    pad: u32,
}

/// Words that are put on top of a picture for an agent, with their place on it from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub text: String,
    pub at: Vec2,
}

pub(crate) struct Letters {
    font: DynamicSdfFont,
    pages: Vec<Image>,
    game_dir: Option<PathBuf>,
    /// Goes up when letters are added.
    pub changes: u64,
}

/// A loaded picture: its number for shaders, and its size in pixels.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Loaded {
    pub texture: u32,
    pub size: [u32; 2],
}

impl Letters {
    pub fn new(gpu: &mut Gpu) -> Result<Letters> {
        Self::for_game(gpu, None)
    }

    /// Loads game fonts first, then built-in Aero Sans, then fontconfig system fallbacks.
    pub fn for_game(gpu: &mut Gpu, game_dir: Option<&Path>) -> Result<Letters> {
        let (primary, fallbacks) = load_font_chain(game_dir);
        let mut font = DynamicSdfFont::new(primary, 512, 512, 48);
        for fb in fallbacks {
            font.add_fallback(fb);
        }
        let (width, height, pixels) = font.page_r8(0).ok_or("no font page 0")?;
        let image = gpu.image(&ImageDesc { width, height, format: Format::R8, ..Default::default() })?;
        gpu.now(|c| c.write_image(&image, 0, 0, pixels))?;
        let _ = font.take_dirty_pages();
        Ok(Letters { font, pages: vec![image], game_dir: game_dir.map(Path::to_path_buf), changes: 1 })
    }

    /// Reloads fonts inside an active command buffer if the game folder changed.
    /// Old page images retire safely once in-flight frames finish.
    pub fn use_game_dir(&mut self, c: &mut aero_gpu::Commands, game_dir: Option<&Path>) -> Result<()> {
        if self.game_dir.as_deref() == game_dir {
            return Ok(());
        }
        let (primary, fallbacks) = load_font_chain(game_dir);
        let mut font = DynamicSdfFont::new(primary, 512, 512, 48);
        for fb in fallbacks {
            font.add_fallback(fb);
        }
        let (width, height, pixels) = font.page_r8(0).ok_or("no font page 0")?;
        let image = c.gpu.image(&ImageDesc { width, height, format: Format::R8, ..Default::default() })?;
        c.write_image(&image, 0, 0, pixels)?;
        c.barrier(aero_gpu::Commands::COPY, aero_gpu::Commands::RASTER);
        let _ = font.take_dirty_pages();
        let next = Letters { font, pages: vec![image], game_dir: game_dir.map(Path::to_path_buf), changes: self.changes + 1 };
        let old = std::mem::replace(self, next);
        old.destroy(c.gpu);
        Ok(())
    }

    /// Uploads finished SDF glyph pages. Returns `true` if any page changed.
    pub fn sync(&mut self, c: &mut aero_gpu::Commands, waits: bool) -> Result<bool> {
        self.font.begin_frame();
        if waits && self.font.pending_count() > 0 {
            self.font.flush_all(Duration::from_secs(5));
        } else {
            let _ = self.font.poll_uploads(400);
        }
        let dirty = self.font.take_dirty_pages();
        if dirty.is_empty() {
            return Ok(false);
        }
        // Prevent overwriting an atlas page while an earlier frame's fragment shader reads it.
        if dirty.iter().any(|&pi| pi < self.pages.len()) {
            c.barrier(aero_gpu::Commands::RASTER, aero_gpu::Commands::COPY);
        }
        for pi in dirty {
            let Some((width, height, pixels)) = self.font.page_r8(pi) else { continue };
            while self.pages.len() <= pi {
                let desc = ImageDesc { width, height, format: Format::R8, ..Default::default() };
                self.pages.push(c.gpu.image(&desc)?);
            }
            c.write_image(&self.pages[pi], 0, 0, pixels)?;
        }
        c.barrier(aero_gpu::Commands::COPY, aero_gpu::Commands::RASTER);
        self.changes += 1;
        Ok(true)
    }

    /// The page of letters that is this texture, counted from 1.
    pub fn page_of(&self, texture: u32) -> Option<u32> {
        self.pages.iter().position(|p| p.texture == texture).map(|n| n as u32 + 1)
    }

    /// Width, height and how far borders are, for each page.
    pub fn sheets(&self) -> impl Iterator<Item = (u32, u32, &[u8])> {
        (0..self.pages.len()).map_while(|n| self.font.page_r8(n))
    }

    #[allow(dead_code)]
    pub fn has_pending(&self) -> bool {
        self.font.pending_count() > 0
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.pages.iter().for_each(|img| gpu.destroy_image(img));
    }

    fn width(&mut self, line: &str) -> f32 {
        self.font.shape_text(line, 1.0, None).iter().map(|pg| pg.glyph.advance).sum()
    }

    /// Lines of words with kerning, Arabic shaping, RTL visual ordering, and fallback pages.
    fn put(&mut self, out: &mut Vec<Flat>, text: &str, align: f32, start: Vec3, right: Vec3, down: Vec3, base: Flat) -> Patch {
        let mut widest = 0.0f32;
        let mut rows = 0;
        for line in text.lines() {
            let shaped = self.font.shape_text(line, 1.0, None);
            let w: f32 = shaped.iter().map(|pg| pg.glyph.advance).sum();
            widest = widest.max(w);
            let x0 = -align * w;
            let row_y = rows as f32 * 1.25 + 0.85;
            for pg in shaped {
                let g = pg.glyph;
                if g.w <= 0.0 {
                    continue;
                }
                let Some(img) = self.pages.get(pg.page as usize) else {
                    continue;
                };
                // `gpos` y_offset is Y-up while `down` points Y-down.
                out.push(Flat {
                    corner: start + right * (x0 + pg.x + g.offset_x) + down * (row_y - pg.y + g.offset_y),
                    across: right * g.w,
                    down: down * g.h,
                    uv: Vec4::from_array(g.uv),
                    image: img.texture,
                    how: base.how | LETTER,
                    ..base
                });
            }
            rows += 1;
        }
        let across = right * widest;
        Patch { corner: start - across * align, across, down: down * (rows as f32 * 1.25), how: base.how, ..Default::default() }
    }
}

fn outline(color: Vec4) -> Vec4 {
    // Dark around light letters, light around dark ones: they can be read on anything.
    let light = color.x * 0.3 + color.y * 0.6 + color.z * 0.1;
    if light > 0.35 { Vec4::new(0.0, 0.0, 0.0, 0.75) } else { Vec4::new(1.0, 1.0, 1.0, 0.75) }
}

/// What is drawn after each other: some flat things, or one effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Run {
    Flats(u32, u32),
    Effect(u32),
}

/// Everything flat in the scene.
#[derive(Default)]
pub(crate) struct Flats {
    /// Those in the world, from the back to the front, and then those on the screen.
    pub all: Vec<Flat>,
    /// The order of what is in the world.
    pub runs: Vec<Run>,
    /// The first one on the screen.
    pub screen: u32,
    /// For each thing where it is as a whole.
    pub patches: Vec<(Entity, Patch)>,
}

/// `effects` are distances and entities of what else is drawn in the world. They are in layer 0.
pub(crate) fn collect(
    scene: &Scene,
    letters: &mut Letters,
    images: &[Loaded],
    effects: &[(f32, u32)],
    eye: &Eye,
    part: f32,
    wide: f32,
) -> Flats {
    let (turn, from) = (eye.place.rotation, eye.place.position);
    let forward = turn * -Vec3::Z;
    let mut order = Vec::with_capacity(scene.sprites.len());
    for (i, s) in scene.sprites.iter().enumerate() {
        let Some(place) = scene.place(s.entity, part) else { continue };
        let far = if s.sprite.screen != 0 { 0.0 } else { (place.position - from).dot(forward) };
        // Those behind the camera can't be seen.
        if far >= 0.0 || eye.camera.flat > 0.0 {
            order.push((s.sprite.screen, s.sprite.layer, far, i, place));
        }
    }
    order.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(b.2.total_cmp(&a.2)).then(a.3.cmp(&b.3)));
    let mut out = Vec::with_capacity(order.len() + 256);
    let mut patches = Vec::with_capacity(order.len() + scene.words.len());
    let screens = order.partition_point(|o| o.0 == 0);
    let sprite = |o: &(u32, i32, f32, usize, aero_math::Affine), out: &mut Vec<Flat>, patches: &mut Vec<(Entity, Patch)>| {
        let one = &scene.sprites[o.3];
        let (s, place) = (&one.sprite, &o.4);
        let image = images[one.image as usize];
        if image.size[0] == 0 {
            // A panel that nobody has painted yet.
            return;
        }
        let (x, y) = (s.size.x * place.scale.x, s.size.y * place.scale.y);
        let (right, up, how) = if s.screen != 0 {
            let v = place.rotation * Vec3::X;
            (Vec3::new(v.x / wide, -v.y, 0.0), Vec3::new(-v.y / wide, -v.x, 0.0), ON_SCREEN)
        } else if s.facing != 0 {
            (turn * Vec3::X, turn * Vec3::Y, 0)
        } else {
            (place.rotation * Vec3::X, place.rotation * Vec3::Y, 0)
        };
        let (across, down) = (right * x, up * -y);
        let (columns, rows) = (s.sheet.x.max(1.0).floor(), s.sheet.y.max(1.0).floor());
        // Small pictures are pixel art: their pixels stay sharp.
        let sharp = !one.is_panel && image.size[0] as f32 / columns <= 128.0 && image.size[1] as f32 / rows <= 128.0;
        let one_flat = |corner: Vec3, frame: u32| {
            let frame = frame % (columns * rows) as u32;
            let (column, row) = ((frame % columns as u32) as f32, (frame / columns as u32) as f32);
            Flat {
                corner,
                across,
                down,
                image: image.texture,
                how: how | if sharp { SHARP } else { 0 } | if one.is_panel { PAINTED } else { 0 } | if s.lit != 0 && how == 0 { LIT } else { 0 },
                soft: 0.0,
                uv: Vec4::new(column / columns, row / rows, (column + 1.0) / columns, (row + 1.0) / rows),
                color: s.tint,
                edge: Vec4::ZERO,
            }
        };
        if let Some((_, tiles)) = (one.map as usize).checked_sub(1).and_then(|i| scene.maps.get(i)) {
            // The place is the lower left corner. Tiles that a flat camera can't see are left out.
            let reach = (eye.camera.flat > 0.0).then(|| eye.camera.flat * (1.0 + wide) + (across.length() + down.length()));
            for (i, cell) in tiles.cells.iter().enumerate().filter(|c| *c.1 > 0) {
                let (column, row) = ((i % tiles.width) as f32, (i / tiles.width) as f32);
                let corner = place.position + across * column - down * (row + 1.0);
                let away = corner - from;
                if reach.is_some_and(|r| (away - forward * away.dot(forward)).length_squared() > r * r) {
                    continue;
                }
                out.push(one_flat(corner, *cell as u32 - 1));
            }
            let (w, h) = (tiles.width as f32, tiles.height as f32);
            let corner = place.position - down * h;
            patches.push((one.entity, Patch { corner, across: across * w, down: down * h, how, ..Default::default() }));
            return;
        }
        let corner = place.position - across * 0.5 - down * 0.5;
        let whole = one_flat(corner, s.frame);
        match (one.bend as usize).checked_sub(1).and_then(|i| scene.bends.get(i)) {
            Some(bend) => {
                // From the space of the picture to where it is seen.
                let (x, y) = (right * place.scale.x, up * place.scale.y);
                let at: Vec<Vec3> = bend.corners(place, |e| scene.place(e, part)).iter().map(|c| place.position + x * c.x + y * c.y).collect();
                let [columns, rows] = bend.grid.cells;
                for i in 0..columns * rows {
                    let (column, row) = (i % columns, i / columns);
                    let first = row * (columns + 1) + column;
                    let [a, b, c, d] = [at[first], at[first + 1], at[first + columns + 1], at[first + columns + 2]];
                    let uv = |x: usize, y: usize| {
                        let (u, v) = (x as f32 / columns as f32, y as f32 / rows as f32);
                        (whole.uv.x + (whole.uv.z - whole.uv.x) * u, whole.uv.y + (whole.uv.w - whole.uv.y) * v)
                    };
                    let ((u, v), (u2, v2)) = (uv(column, row), uv(column + 1, row + 1));
                    let (across, down) = (b - a, c - a);
                    let edge = (d - a - across - down).extend(0.0);
                    out.push(Flat { corner: a, across, down, edge, uv: Vec4::new(u, v, u2, v2), how: whole.how | BENT, ..whole });
                }
            }
            None => out.push(whole),
        }
        // What is on the screen is told as words, not as things.
        if how == 0 {
            patches.push((one.entity, Patch { corner, across, down, how, ..Default::default() }));
        }
    };
    let mut words = |w: &Words, out: &mut Vec<Flat>, patches: &mut Vec<(Entity, Patch)>| {
        let Some(place) = scene.place(w.entity, part) else { return };
        let l = &w.label;
        let base = Flat { color: l.color, edge: outline(l.color), soft: 0.12, ..Default::default() };
        let patch = if l.screen != 0 {
            let start = place.position - Vec3::new(0.0, l.size * 0.5, 0.0);
            let base = Flat { how: ON_SCREEN, ..base };
            letters.put(out, &w.text, l.align, start, Vec3::X * (l.size / wide), Vec3::Y * l.size, base)
        } else {
            if (place.position - from).dot(forward) < 0.0 && eye.camera.flat == 0.0 {
                return;
            }
            let (right, down) = (turn * Vec3::X * l.size, turn * Vec3::Y * -l.size);
            letters.put(out, &w.text, l.align, place.position - down * 0.5, right, down, base)
        };
        if l.screen == 0 {
            patches.push((w.entity, patch));
        }
    };
    // Nothing in the world is mixed by hand if there is only one kind of it.
    let mut effects = effects.to_vec();
    effects.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut effects = effects.into_iter().peekable();
    let (mut runs, mut first) = (Vec::new(), 0);
    let mut flush = |end: usize, runs: &mut Vec<Run>| {
        if end as u32 > first {
            runs.push(Run::Flats(first, end as u32 - first));
            first = end as u32;
        }
    };
    for o in &order[..screens] {
        while let Some((_, index)) = effects.next_if(|e| o.1 > 0 || o.1 == 0 && e.0 > o.2) {
            flush(out.len(), &mut runs);
            runs.push(Run::Effect(index));
        }
        sprite(o, &mut out, &mut patches);
    }
    flush(out.len(), &mut runs);
    runs.extend(effects.map(|e| Run::Effect(e.1)));
    scene.words.iter().filter(|w| w.label.screen == 0).for_each(|w| words(w, &mut out, &mut patches));
    flush(out.len(), &mut runs);
    let screen = out.len() as u32;
    order[screens..].iter().for_each(|o| sprite(o, &mut out, &mut patches));
    scene.words.iter().filter(|w| w.label.screen != 0).for_each(|w| words(w, &mut out, &mut patches));
    // Fire and smoke are things that a player sees, too.
    for e in scene.effects.iter().filter(|e| e.is_lasting() || e.kind == "explosion" && scene.seconds - e.since < 1.5) {
        let Some(place) = scene.place(e.entity, part) else { continue };
        let k = e.effect.size;
        let (across, down) = (turn * Vec3::X * k, turn * Vec3::Y * -k);
        let corner = place.position + Vec3::Y * (0.5 * k) - across * 0.5 - down * 0.5;
        patches.push((e.entity, Patch { corner, across, down, ..Default::default() }));
    }
    Flats { all: out, runs, screen, patches }
}

/// Names on top of everything. Those that would cover each other move down.
pub(crate) fn tags(tags: &[Tag], letters: &mut Letters, out: &mut Vec<Flat>, size: Vec2) {
    let height = (16.0 / size.y).max(0.022);
    let right = Vec3::X * (height * size.y / size.x);
    let mut taken: Vec<[f32; 4]> = Vec::new();
    for tag in tags {
        let wide = letters.width(&tag.text) * right.x;
        let x = tag.at.x.clamp(wide * 0.5, (1.0 - wide * 0.5).max(wide * 0.5));
        let mut y = tag.at.y.clamp(0.0, 1.0 - height * 1.1);
        for _ in 0..12 {
            let box_ = [x - wide * 0.5, y, x + wide * 0.5, y + height];
            if !taken.iter().any(|t| box_[0] < t[2] && t[0] < box_[2] && box_[1] < t[3] && t[1] < box_[3]) {
                break;
            }
            y += height * 1.05;
        }
        taken.push([x - wide * 0.5, y, x + wide * 0.5, y + height]);
        let base = Flat { color: Vec4::new(1.0, 0.93, 0.4, 1.0), edge: Vec4::new(0.0, 0.0, 0.0, 1.0), soft: 0.2, how: ON_SCREEN, ..Default::default() };
        letters.put(out, &tag.text, 0.5, Vec3::new(x, y, 0.0), right, Vec3::Y * height, base);
    }
}
