//! One frame, pass by pass.
use crate::book::Book;
use crate::cells::Cells;
use crate::rays::Rays;
use crate::camera::{cascades, jitter, view, Eye, CASCADES};
use crate::data::*;
use crate::effects::Effects;
use crate::flat::{collect, Flat, Flats, Letters, Loaded, Patch, Run, Tag};
use crate::mesh::{Mesh, Shape};
use crate::scene::{fog, Scene};
use crate::shapes::make;
use crate::{Result, Targets};
use aero_gpu::{Buffer, Commands, Format, Gpu, Image, ImageDesc, Memory, Pass, Pipeline, Target};
use aero_math::{Vec2, Vec4};
use aero_world::Entity;
use std::path::Path;

const COMPUTE: [&str; 22] = [
    "render/mirror.comp",
    "render/mirror_calm.comp",
    "render/gather_smooth.comp",
    "render/gather.comp",
    "render/gather_calm.comp",
    "render/lamps_calm.comp",
    "render/lamps.comp",
    "render/probe_pick.comp",
    "render/probe_trace.comp",
    "render/cull.comp",
    "render/pyramid.comp",
    "render/surface.comp",
    "render/sky.comp",
    "render/half.comp",
    "render/dark.comp",
    "render/light.comp",
    "render/steady.comp",
    "render/bloom.comp",
    "render/finish.comp",
    "render/meter.comp",
    "render/seen.comp",
    "render/seen_flat.comp",
];

/// Clusters to draw: a header for the indirect command, then pairs of instance and cluster.
struct Lists {
    /// How many clusters fit.
    room: u32,
    /// The camera's two passes, then one for each cascade.
    drawn: Vec<Buffer>,
    later: Buffer,
}

pub struct Renderer {
    pub book: Book,
    /// Base directory for static glTF models and PNG material maps.
    pub assets: Option<std::path::PathBuf>,
    pub models: crate::Models,
    maps: crate::assets::Maps,
    /// Latest import failure, for the live log.
    pub asset_error: Option<String>,
    meshes: Vec<Mesh>,
    /// The mesh for each of the scene's shapes. `None` if there is no such shape.
    known: Vec<Option<u32>>,
    known_for: Vec<String>,
    names: Vec<String>,
    lists: Option<Lists>,
    rays: Rays,
    cells: Cells,
    sky: Image,
    shadows: Image,
    /// Clusters looked at in the last frame.
    pub clusters: u32,
    /// Whose each instance of the last frame was.
    pub drawn: Vec<Entity>,
    /// Sprites and words of the last frame.
    pub(crate) flats: Flats,
    flat_list: u64,
    /// Words to put on top of the next pictures.
    pub tags: Vec<Tag>,
    letters: Letters,
    white: Image,
    effects: Effects,
    has_effects: bool,
    /// The last frame's data, while its commands are recorded.
    frame: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CullPush {
    frame: u64,
    list: u64,
    later: u64,
    view: u32,
    pass: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DrawPush {
    frame: u64,
    list: u64,
    view: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct To<const N: usize> {
    frame: u64,
    to: [u32; N],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Level {
    from: u32,
    level: u32,
    to: u32,
    size: [u32; 2],
    wraps: u32,
    limit: f32,
}

const SKY: [u32; 2] = [256, 128];

fn groups(size: [u32; 2]) -> [u32; 3] {
    [size[0].div_ceil(8), size[1].div_ceil(8), 1]
}

fn level_size(size: [u32; 2], level: u32) -> [u32; 2] {
    size.map(|n| (n >> level).max(1))
}

const COMPUTE_TO_COMPUTE: (u64, u64) = (Commands::COMPUTE, Commands::COMPUTE);

impl Renderer {
    /// Retires all device resources after the last frame using them.
    pub fn destroy(self, gpu: &mut Gpu) {
        self.book.destroy(gpu);
        self.maps.destroy(gpu);
        for mesh in self.meshes {
            mesh.destroy(gpu);
        }
        if let Some(lists) = self.lists {
            for buffer in lists.drawn.iter().chain([&lists.later]) {
                gpu.destroy_buffer(buffer);
            }
        }
        self.effects.destroy(gpu);
        gpu.destroy_image(&self.letters.image);
        gpu.destroy_image(&self.white);
        self.rays.destroy(gpu);
        gpu.destroy_image(&self.sky);
        gpu.destroy_image(&self.shadows);
    }

    pub fn new(gpu: &mut Gpu, shaders: &Path) -> Result<Renderer> {
        let drawings: [(&'static str, &[&'static str], &[Format]); 4] = [
            ("clusters", &["render/cluster.mesh", "render/cluster.frag"], &[Format::Rg32u]),
            ("shadows", &["render/shadow.mesh"], &[]),
            ("flat in the world", &["render/flat.vert", "render/flat.frag"], &[Format::Rgba16f]),
            ("flat on the screen", &["render/flat.vert", "render/flat.frag"], &[Format::Rgba8]),
        ];
        let book = Book::open(gpu, shaders, &COMPUTE, &drawings)?;
        let [width, height] = SKY;
        let sky = gpu.image(&ImageDesc { width, height, mips: 7, format: Format::Rgba16f, ..Default::default() })?;
        let shadows =
            gpu.image(&ImageDesc { width: 4096, height: 4096, format: Format::Depth, target: true, ..Default::default() })?;
        let white = gpu.image(&ImageDesc { width: 1, height: 1, ..Default::default() })?;
        gpu.now(|c| c.write_image(&white, 0, 0, &[255; 4]))?;
        let (letters, effects) = (Letters::new(gpu)?, Effects::new(gpu)?);
        Ok(Renderer { rays: Rays::default(), cells: Cells::default(), flats: Flats::default(), flat_list: 0, tags: Vec::new(), letters, white, effects, has_effects: false, models: Default::default(), assets: None, maps: Default::default(), asset_error: None, book, meshes: Vec::new(), known: Vec::new(), known_for: Vec::new(), names: Vec::new(), lists: None, sky, shadows, clusters: 0, drawn: Vec::new(), frame: 0 })
    }

    /// Gives a name to triangles, for models that ask for it. It replaces an older one.
    pub fn add_shape(&mut self, c: &mut Commands, name: &str, shape: &Shape) -> Result<()> {
        let mesh = Mesh::upload(c, &shape.cut()?)?;
        let number = match self.names.iter().position(|n| n == name) {
            Some(i) => {
                let old = std::mem::replace(&mut self.meshes[i], mesh);
                old.destroy(c.gpu);
                i
            }
            None => {
                self.names.push(name.into());
                self.meshes.push(mesh);
                self.meshes.len() - 1
            }
        };
        let _ = number;
        // Models that waited for it are looked up again.
        self.known.clear();
        Ok(())
    }

    fn find_shapes(&mut self, c: &mut Commands, scene: &Scene) -> Result<()> {
        // Another scene counts its shapes in another order.
        if !scene.shapes.starts_with(&self.known_for) {
            self.known.clear();
        }
        if self.known_for.len() != scene.shapes.len() || self.known.is_empty() {
            self.known_for.clone_from(&scene.shapes);
        }
        self.known.resize(scene.shapes.len(), None);
        for item in &scene.items {
            let index = item.shape as usize;
            if self.known[index].is_some() { continue; }
            let name = &scene.shapes[index];
            if !self.names.contains(name) {
                let cut = match &self.assets {
                    Some(root) if name.ends_with(".glb") || name.ends_with(".gltf") => {
                        let loaded = self.models.get(root,name).and_then(|rig| rig.borrow_mut().cut());
                        match loaded {
                            Ok(cut) => Some(cut),
                            Err(e) => {
                                self.asset_error = Some(e.clone());
                                return Err(e);
                            }
                        }
                    }
                    _ => make(name).map(|shape| shape.cut()).transpose()?,
                };
                if let Some(cut) = cut {
                    let mesh = Mesh::upload(c, &cut)?;
                    self.names.push(name.clone());
                    self.meshes.push(mesh);
                }
            }
            self.known[index] = self.names.iter().position(|n| n == name).map(|i| i as u32);
        }
        Ok(())
    }

    /// Half the size of a shape at scale 1, for physics and for editing.
    pub fn half_size(&self, name: &str) -> Option<aero_math::Vec3> {
        self.names.iter().position(|n| n == name).map(|i| self.meshes[i].bounds.half())
    }

    fn make_lists(&mut self, gpu: &mut Gpu, count: u32) -> Result<()> {
        if self.lists.as_ref().is_some_and(|l| l.room >= count) {
            return Ok(());
        }
        if let Some(old) = self.lists.take() {
            old.drawn.iter().chain([&old.later]).for_each(|b| gpu.destroy_buffer(b));
        }
        let room = count.next_power_of_two().max(4096);
        let mut list = || gpu.buffer(16 + room as u64 * 8, Memory::Gpu);
        let drawn = (0..2 + CASCADES).map(|_| list()).collect::<Result<Vec<_>>>()?;
        self.lists = Some(Lists { room, drawn, later: list()? });
        Ok(())
    }

    /// Draws the scene into `targets.output`. `part` is how far it is between the last two ticks, `seconds` how
    /// long the last frame took.
    pub fn draw(&mut self, c: &mut Commands, targets: &mut Targets, scene: &Scene, eye: &Eye, part: f32, seconds: f32) -> Result<()> {
        self.asset_error = None;
        self.flats = Flats::default();
        self.find_shapes(c, scene)?;
        let size = Vec2::new(targets.size[0] as f32, targets.size[1] as f32);
        let output = Vec2::new(targets.output_size[0] as f32, targets.output_size[1] as f32);
        let shift = jitter(targets.frames);
        let steady = eye.matrix(size, Vec2::ZERO);
        let matrix = eye.matrix(size, shift);
        let steady_before = if targets.frames == 0 { steady } else { targets.before };

        // What there is to draw.
        let (mut instances, mut chunks, mut total) = (Vec::with_capacity(scene.items.len()), Vec::new(), 0u32);
        let mut meshes: Vec<MeshData> = self.meshes.iter().map(|m| m.data).collect();
        let mut scene_entities = Vec::with_capacity(scene.items.len());
        for item in &scene.items {
            let Some(Some(mesh)) = self.known.get(item.shape as usize).copied() else { continue };
            let Some(place) = scene.place(item.entity, part) else { continue };
            let now = rows(&place.matrix());
            let i = item.entity.index as usize;
            if targets.moved.len() <= i {
                targets.moved.resize(i + 1, (0, [Vec4::ZERO; 3]));
            }
            let (generation, old) = targets.moved[i];
            let before = if generation == item.entity.generation && targets.frames > 0 { old } else { now };
            targets.moved[i] = (item.entity.generation, now);
            let still = mesh;
            let (mesh, clusters) = if let (Some(root),Some((clip,time))) = (&self.assets,&item.animation) {
                let name = &scene.shapes[item.shape as usize];
                let pose = self.models.get(root,name).and_then(|rig| {
                    if let Some(request) = &item.pending {
                        rig.borrow().clip(request)?;
                    }
                    let outgoing = item.outgoing.as_ref().map(|(name,t,w)| (name.as_str(),*t,*w));
                    rig.borrow_mut().write(c,meshes[mesh as usize],clip,*time,outgoing)
                });
                let (data,count) = pose.map_err(|e| {
                    self.asset_error = Some(e.clone());
                    e
                })?;
                meshes.push(data);
                (meshes.len() as u32 - 1, count)
            } else {
                (mesh,self.meshes[mesh as usize].cluster_count)
            };
            for first in (0..clusters).step_by(64) {
                chunks.push(Chunk { instance: instances.len() as u32, first, count: (clusters - first).min(64) });
            }
            total += clusters;
            scene_entities.push(item.entity);
            let size = place.scale.abs().max_element();
            self.rays.add(&self.meshes[still as usize], meshes[mesh as usize].vertices, item.entity, now, instances.len() as u32);
            instances.push(Instance { rows: now, before, mesh, material: item.material, entity: item.entity.index, size });
        }
        self.clusters = total;
        self.drawn = scene_entities;
        self.make_lists(c.gpu, total)?;
        let materials = if let Some(root) = &self.assets {
            if let Err(e) = self.maps.prepare(c, root, scene) {
                self.asset_error = Some(e.clone());
                return Err(e);
            }
            &self.maps.materials
        } else {
            &scene.materials
        };
        let lists = self.lists.as_ref().ok_or("no lists")?;
        let (sun, sun_color, sun_size) = scene.sun(part);
        let squares = cascades(eye, sun);
        let hides = eye.camera.flat == 0.0;
        let mut views = vec![view(matrix, steady_before, eye.place.position, hides, eye.detail(size))];
        views.extend(squares.iter().map(|s| view(s.0, s.0, eye.place.position, false, 1.0 / s.2)));
        let lights = scene.lights(part);
        let rays = c.zone("ray structures", |c| self.rays.build(c))?;
        targets.probes.prepare(c);
        let cells = self.cells.fill(&lights, eye.place.position);
        let (starts, list) = (c.data(&self.cells.starts)?, c.data(&self.cells.list)?);
        let cells = c.data(&[crate::cells::Table { head: cells, starts, list }])?;
        let (this, last) = (targets.frames as usize % 2, 1 - targets.frames as usize % 2);
        let lamps = if rays != 0 { targets.lamps_calm[targets.frames as usize % 2].map(|i| i.texture) } else { [0; 2] };

        let (fog_color, fog) = fog(&scene.sky);
        let [history, next] = if targets.frames % 2 == 0 { targets.steady } else { [targets.steady[1], targets.steady[0]] };
        let is_topped = !(scene.sprites.is_empty() && scene.words.is_empty() && self.tags.is_empty() && scene.effects.is_empty() && !self.has_effects);
        self.has_effects = !scene.effects.is_empty();
        let shown = if is_topped { targets.topped.texture } else { next.texture };
        let look = &scene.look;
        let frame = FrameData {
            matrix,
            inverse_matrix: matrix.inverse(),
            steady,
            steady_before,
            eye: eye.place.position,
            near: eye.camera.near,
            sun,
            sun_size,
            sun_color,
            sky_light: scene.sky.light,
            fog_color,
            fog,
            size,
            output_size: output,
            jitter: shift,
            jitter_before: jitter(targets.frames.wrapping_sub(1)),
            time: scene.seconds as f32,
            exposure: eye.camera.exposure,
            clouds: scene.sky.clouds,
            number: targets.frames,
            light_count: lights.len() as u32,
            chunk_count: chunks.len() as u32,
            flags: if targets.frames == 0 { FIRST_FRAME } else { 0 },
            most_clusters: lists.room,
            cascades: squares.map(|s| Vec4::new(s.1, s.2, 0.0, 0.0)),
            meshes: c.data(&meshes)?,
            instances: c.data(&instances)?,
            materials: c.data(materials)?,
            lights: c.data(&lights)?,
            chunks: c.data(&chunks)?,
            views: c.data(&views)?,
            images: Images {
                visible: targets.visible.texture,
                depth: targets.depth.texture,
                pyramid: targets.pyramid.texture,
                pyramid_mips: targets.pyramid.desc.mips,
                color: targets.color.texture,
                normal: targets.normal.texture,
                motion: targets.motion.texture,
                light: targets.light.texture,
                history: history.texture,
                sky: self.sky.texture,
                shadows: self.shadows.texture,
                bloom: targets.bloom.texture,
                dark: targets.dark.texture,
                glow: targets.glow.texture,
                resolved: shown,
                noise: 0,
            },
            look: LookData {
                bloom: look.bloom,
                contrast: look.contrast,
                saturation: look.saturation,
                warmth: look.warmth,
                vignette: look.vignette,
                grain: look.grain,
                fade: look.fade,
                flat_height: eye.camera.flat,
            },
            meter: targets.meter.address,
            rays,
            cells,
            probes: targets.probes.lights.address,
            spans: targets.probes.spans.address,
            wanted: targets.probes.wanted.address,
            size_before: Vec2::new(targets.size_before[0] as f32, targets.size_before[1] as f32),
            traced: TracedImages { lamps: lamps[0], lamps_whole: lamps[1], gathered: if rays != 0 { targets.gathered[4][0].texture } else { 0 }, mirror: if rays != 0 { targets.mirror[1 + this].texture } else { 0 }, gathered_lean: targets.gathered[4][1].texture, sun_seen: if rays != 0 { targets.sun_seen[1 + this].texture } else { 0 }, ..Default::default() },
        };
        let frame = c.data(&[frame])?;
        self.frame = frame;

        self.cull_and_draw(c, targets, frame, chunks.len() as u32, rays == 0)?;
        let get = |name: &str| self.book.get(name);
        c.barrier(Commands::RASTER, Commands::COMPUTE);
        let (from, to) = COMPUTE_TO_COMPUTE;
        let (small, full) = (groups(targets.size), groups(targets.output_size));

        let (surface, half) = (get("render/surface.comp")?, get("render/half.comp")?);
        c.zone("surface", |c| {
            let push = To {
                frame,
                to: [targets.color.storage, targets.normal.storage, targets.motion.storage, targets.glow.storage],
            };
            c.dispatch(&surface, &push, small);
        });
        let sky = get("render/sky.comp")?;
        c.zone("sky", |c| {
            c.dispatch(&sky, &To { frame, to: [self.sky.storage, SKY[0], SKY[1], 0] }, groups(SKY));
            smaller(c, &half, &self.sky, true, 3e4);
        });
        c.barrier(from, to);
        if rays == 0 {
            let dark = get("render/dark.comp")?;
            c.zone("dark", |c| c.dispatch(&dark, &To { frame, to: [targets.dark.storage, 0] }, small));
        }
        if lamps[0] != 0 {
            let trace = get("render/lamps.comp")?;
            let calm = get("render/lamps_calm.comp")?;
            let raw = [targets.lamps[0], targets.lamps[1], targets.sun_seen[0]];
            c.zone("direct", |c| c.dispatch(&trace, &To { frame, to: raw.map(|i| i.storage) }, small));
            c.barrier(from, to);
            c.zone("direct calm", |c| {
                let ([a, b], [old_a, old_b]) = (targets.lamps, targets.lamps_calm[last]);
                let [to_a, to_b] = targets.lamps_calm[this];
                let sun = [targets.sun_seen[0].texture, targets.sun_seen[1 + last].texture, targets.sun_seen[1 + this].storage];
                c.dispatch(&calm, &To { frame, to: [a.texture, b.texture, old_a.texture, old_b.texture, to_a.storage, to_b.storage, sun[0], sun[1], sun[2]] }, small);
            });
        }
        if rays != 0 {
            let (pick, trace) = (get("render/probe_pick.comp")?, get("render/probe_trace.comp")?);
            let (gather, calm) = (get("render/gather.comp")?, get("render/gather_calm.comp")?);
            let ([a, b], [old_a, old_b], [to_a, to_b]) = (targets.gathered[0], targets.gathered[1 + last], targets.gathered[1 + this]);
            let half = groups(targets.size.map(|n| n.div_ceil(2)));
            c.zone("gather", |c| c.dispatch(&gather, &To { frame, to: [a.storage, b.storage] }, half));
            c.barrier(from, to);
            c.zone("gather calm", |c| c.dispatch(&calm, &To { frame, to: [a.texture, b.texture, old_a.texture, old_b.texture, to_a.storage, to_b.storage] }, half));
            let smooth = get("render/gather_smooth.comp")?;
            c.zone("gather smooth", |c| {
                let mut from_pair = targets.gathered[1 + this];
                for (step, to_pair) in [(1u32, targets.gathered[4]), (2, targets.gathered[3]), (4, targets.gathered[4])] {
                    c.barrier(from, to);
                    let [a, b] = from_pair.map(|i| i.texture);
                    let [to_a, to_b] = to_pair.map(|i| i.storage);
                    c.dispatch(&smooth, &To { frame, to: [a, b, to_a, to_b, step, 0] }, half);
                    from_pair = to_pair;
                }
            });
            let (mirror, calm) = (get("render/mirror.comp")?, get("render/mirror_calm.comp")?);
            c.zone("mirror", |c| c.dispatch(&mirror, &To { frame, to: [targets.mirror[0].storage, 0] }, small));
            c.barrier(from, to);
            c.zone("mirror calm", |c| {
                let [raw, old, new] = [targets.mirror[0].texture, targets.mirror[1 + last].texture, targets.mirror[1 + this].storage];
                c.dispatch(&calm, &To { frame, to: [raw, old, targets.lamps_calm[last][0].texture, new] }, small);
            });
            c.zone("probes", |c| targets.probes.refresh(c, &pick, &trace, frame));
        }
        c.barrier(from, to);
        let light = get("render/light.comp")?;
        c.zone("light", |c| c.dispatch(&light, &To { frame, to: [targets.light.storage, 0] }, small));
        c.barrier(from, to);
        let join = get("render/steady.comp")?;
        let also = if is_topped { targets.topped.storage } else { 0 };
        c.zone("steady", |c| c.dispatch(&join, &To { frame, to: [next.storage, also, targets.topped_depth.storage] }, full));
        c.barrier(from, to);
        if is_topped {
            self.draw_flat(c, targets, scene, eye, part, steady)?;
        }

        let get = |name: &str| self.book.get(name);
        let (bloom, bloom_size) = (get("render/bloom.comp")?, targets.bloom.size());
        c.zone("bloom", |c| {
            let push = Level { from: shown, level: 0, to: targets.bloom.storage, size: bloom_size, wraps: 0, limit: 6e4 };
            c.dispatch(&half, &push, groups(bloom_size));
            smaller(c, &half, &targets.bloom, false, 6e4);
            for level in (0..targets.bloom.desc.mips - 1).rev() {
                c.barrier(from, to);
                let size = level_size(bloom_size, level);
                // The eye measures light in level 4, so that one keeps more of its own.
                let part = if level >= 4 { 0.4f32 } else { 0.55 };
                let push = (targets.bloom.texture, level + 1, targets.bloom.storage + level, size, part);
                c.dispatch(&bloom, &BloomPush::from(push), groups(size));
            }
        });
        c.barrier(from, to);
        let meter = get("render/meter.comp")?;
        let finish = get("render/finish.comp")?;
        c.zone("finish", |c| {
            let push = FinishPush { frame, meter: targets.meter.address, to: targets.output.storage, seconds };
            c.dispatch(&meter, &push, [1, 1, 1]);
            c.barrier(Commands::COMPUTE, Commands::COMPUTE);
            c.dispatch(&finish, &push, full);
        });
        self.draw_screen(c, targets)?;
        c.barrier(Commands::ALL, Commands::ALL);
        targets.frames += 1;
        targets.before = steady;
        targets.size_before = targets.size;
        Ok(())
    }

    /// Sprites, words and particles on top of the joined frames.
    fn draw_flat(&mut self, c: &mut Commands, targets: &Targets, scene: &Scene, eye: &Eye, part: f32, matrix: aero_math::Mat4) -> Result<()> {
        let sky = self.sky.texture;
        let (effects, view) = c.zone("effects", |c| self.effects.step(c, targets, scene, eye, matrix, sky, part))?;
        let mut images = Vec::with_capacity(scene.pictures.len());
        for name in &scene.pictures {
            images.push(match &self.assets {
                Some(root) if !name.is_empty() => self.maps.image(c, root, name).inspect_err(|e| self.asset_error = Some(e.clone()))?,
                _ => Loaded { texture: self.white.texture, size: [1, 1] },
            });
        }
        let size = Vec2::new(targets.output_size[0] as f32, targets.output_size[1] as f32);
        self.flats = collect(scene, &self.letters, &images, &effects, eye, part, size.x / size.y);
        crate::flat::tags(&self.tags, &self.letters, &mut self.flats.all, size);
        self.flat_list = c.data(&self.flats.all)?;
        if self.flats.runs.is_empty() {
            return Ok(());
        }
        let pipeline = self.book.get("flat in the world")?;
        c.zone("flat", |c| {
            c.barrier(Commands::COMPUTE, Commands::RASTER);
            c.begin(&Pass { colors: &[Target::keep(&targets.topped)], ..Default::default() });
            for run in &self.flats.runs {
                match *run {
                    Run::Flats(first, count) => {
                        let list = self.flat_list + first as u64 * std::mem::size_of::<Flat>() as u64;
                        c.draw(&pipeline, &[self.frame, list], 6, count);
                    }
                    Run::Effect(index) => self.effects.draw(c, index, &view)?,
                }
            }
            c.end();
            c.barrier(Commands::RASTER, Commands::COMPUTE);
            Ok(())
        })
    }

    /// Sprites and words on the finished picture.
    fn draw_screen(&mut self, c: &mut Commands, targets: &Targets) -> Result<()> {
        let count = self.flats.all.len() as u32 - self.flats.screen;
        if count == 0 {
            return Ok(());
        }
        let pipeline = self.book.get("flat on the screen")?;
        let list = self.flat_list + self.flats.screen as u64 * std::mem::size_of::<Flat>() as u64;
        c.barrier(Commands::COMPUTE, Commands::RASTER);
        c.begin(&Pass { colors: &[Target::keep(&targets.output)], ..Default::default() });
        c.draw(&pipeline, &[self.frame, list], 6, count);
        c.end();
        Ok(())
    }

    fn cull_and_draw(&self, c: &mut Commands, targets: &Targets, frame: u64, chunks: u32, shadows_from_image: bool) -> Result<()> {
        let lists = self.lists.as_ref().ok_or("no lists")?;
        let cull = self.book.get("render/cull.comp")?;
        let (clusters, shadows) = (self.book.get("clusters")?, self.book.get("shadows")?);
        let pyramid = self.book.get("render/pyramid.comp")?;
        // Rows of 256 groups for drawing, and one row for the second look.
        let empty = c.room(16)?;
        empty.write(0, &[256u32, 0, 1, 0]);
        for list in &lists.drawn {
            c.copy(&empty, list, 0);
        }
        let none = c.room(16)?;
        none.write(0, &[0u32, 1, 1, 0]);
        c.copy(&none, &lists.later, 0);
        c.barrier(Commands::COPY, Commands::COMPUTE);
        let count = [chunks.min(32768), chunks.div_ceil(32768).max(1), 1];
        let push = |list: usize, view: usize, pass: u32| CullPush {
            frame,
            list: lists.drawn[list].address,
            later: lists.later.address,
            view: view as u32,
            pass,
        };
        let ready = Commands::INDIRECT | Commands::RASTER | Commands::COMPUTE;
        c.zone("cull", |c| {
            let views = if shadows_from_image { 1 + CASCADES } else { 1 };
            for (list, view) in [(0, 0), (2, 1), (3, 2), (4, 3), (5, 4)].into_iter().take(views) {
                c.dispatch(&cull, &push(list, view, 0), count);
            }
        });
        c.barrier(Commands::COMPUTE, ready);
        let draw = |c: &mut Commands, list: usize, is_first: bool| {
            let (visible, depth) = if is_first {
                (Target::clear_whole(&targets.visible, [0; 4]), Target::clear(&targets.depth, [0.0; 4]))
            } else {
                (Target::keep(&targets.visible), Target::keep(&targets.depth))
            };
            let area = Some([0, 0, targets.size[0], targets.size[1]]);
            c.begin(&Pass { colors: &[visible], depth: Some(depth), area, ..Default::default() });
            let push = DrawPush { frame, list: lists.drawn[list].address, view: 0, pad: 0 };
            c.draw_mesh_indirect(&clusters, &push, &lists.drawn[list], 0);
            c.end();
        };
        c.zone("draw", |c| draw(c, 0, true));
        c.barrier(Commands::RASTER, Commands::COMPUTE);
        c.zone("pyramid", |c| depth_levels(c, &pyramid, targets));
        c.barrier(Commands::COMPUTE, Commands::COMPUTE | Commands::INDIRECT);
        c.zone("cull again", |c| c.dispatch_indirect(&cull, &push(1, 0, 1), &lists.later, 0));
        c.barrier(Commands::COMPUTE, ready);
        c.zone("draw again", |c| draw(c, 1, false));
        // The next frame hides things behind all of this one's depth.
        c.barrier(Commands::RASTER, Commands::COMPUTE);
        c.zone("pyramid", |c| depth_levels(c, &pyramid, targets));
        if !shadows_from_image {
            return Ok(());
        }
        c.zone("shadows", |c| {
            for i in 0..CASCADES {
                let area = Some([(i as u32 & 1) * 2048, (i as u32 >> 1) * 2048, 2048, 2048]);
                let depth = Some(Target::clear(&self.shadows, [0.0; 4]));
                c.begin(&Pass { depth, area, bias: [-1.0, -1.5], ..Default::default() });
                let push = DrawPush { frame, list: lists.drawn[2 + i].address, view: 1 + i as u32, pad: 0 };
                c.draw_mesh_indirect(&shadows, &push, &lists.drawn[2 + i], 0);
                c.end();
            }
        });
        Ok(())
    }

    pub(crate) fn count_pixels(&self, c: &mut Commands, targets: &Targets, to: &Buffer) -> Result<()> {
        let seen = self.book.get("render/seen.comp")?;
        c.dispatch(&seen, &To { frame: self.frame, to: [to.address as u32, (to.address >> 32) as u32] }, groups(level_size(targets.size, 1)));
        if !self.flats.patches.is_empty() {
            let first = self.drawn.len() as u32;
            let numbered = |(i, p): (usize, &(Entity, Patch))| {
                let mut patch = p.1;
                patch.number = first + i as u32;
                patch
            };
            let list: Vec<Patch> = self.flats.patches.iter().enumerate().map(numbered).collect();
            let push = [self.frame, to.address, c.data(&list)?, list.len() as u64];
            c.dispatch(&self.book.get("render/seen_flat.comp")?, &push, [(list.len() as u32).div_ceil(64), 1, 1]);
        }
        Ok(())
    }
}

/// Fills the smaller levels of an image from its first.
fn smaller(c: &mut Commands, half: &Pipeline, image: &Image, wraps: bool, limit: f32) {
    for level in 1..image.desc.mips {
        c.barrier(Commands::COMPUTE, Commands::COMPUTE);
        let size = level_size(image.size(), level);
        let push = Level { from: image.texture, level: level - 1, to: image.storage + level, size, wraps: wraps as u32, limit };
        c.dispatch(half, &push, groups(size));
    }
}

fn depth_levels(c: &mut Commands, pyramid: &Pipeline, targets: &Targets) {
    let image = &targets.pyramid;
    for level in 0..image.desc.mips {
        if level > 0 {
            c.barrier(Commands::COMPUTE, Commands::COMPUTE);
        }
        let size = level_size(image.size(), level);
        let (from, above, full) = if level == 0 { (targets.depth.texture, 0, targets.size) } else { (image.texture, level - 1, level_size(image.size(), level - 1)) };
        let [w, h] = size;
        c.dispatch(pyramid, &[from, above, image.storage + level, w, h, full[0], full[1]], groups(size));
    }
}
