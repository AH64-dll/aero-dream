//! One frame, pass by pass.
use crate::book::{Book, How, Named};
use crate::cells::Cells;
use crate::rays::{BentPart, Rays};
use crate::chosen::Chosen;
use crate::camera::{cascades, jitter, shadow_side, view, Eye, Sight, CASCADES, SHADOW_SIZE};
use crate::data::*;
use crate::weather::Weather;
use crate::effects::Effects;
use crate::marks::{Marks, MarksPush};
use crate::ground::{biome_tint, looks_for, whole_material_with_params, LAYERS};
use crate::beside::Beside;
use crate::plant_atlas::{ensure_plant_atlases, FoliagePixels, PlantAtlasPaths};
use crate::plant_impostor::{ensure_impostor_atlas, ImpostorAtlas, IMP_NAMES, IMP_SPECIES};
use crate::plants::{is_forest_plant, plant_look, plant_parts, spot, wind_rows, Felled, PlantPart, Plants};
use crate::flat::{Flat, Flats, Patch, Run, Tag, LETTER};
use crate::letters::Letters;
use crate::bend::Bends;
use crate::kept::{source_of, Kept};
use crate::library::Library;
use crate::mesh::Stock;
use crate::pose::{Playing, Pose};
use crate::scene::{fog, light as light_of, Scene};
use crate::skies::Skies;
use crate::surfaces_card::SheetData;
use crate::textures::Textures;
use crate::flames::FlamePush;
use crate::trails::{Knot, TrailPush};
use crate::targets::Onto;
use crate::{Result, Targets};
use aero_gpu::{Buffer, Commands, Format, Gpu, Image, ImageDesc, Memory, Pass, Pipeline, Target};
use aero_assets::{PictureFile, NONE_U32};
use aero_math::{Affine, Mat4, Quat, Vec2, Vec3, Vec4};
use aero_world::Entity;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

const COMPUTE: [&str; 59] = [
    "render/weather.comp",
    "render/fall.comp",
    "render/above.comp",
    "render/drawn.comp",
    "render/moved.comp",
    "render/blur.comp",
    "render/unsharp.comp",
    "render/focus.comp",
    "render/ui_blur.comp",
    "render/air_wall.comp",
    "render/air_turns.comp",
    "render/air_move.comp",
    "render/air_press.comp",
    "render/air_busy.comp",
    "render/air_wide.comp",
    "render/air_join.comp",
    "render/air_carry.comp",
    "render/air_lit.comp",
    "render/air_seen.comp",
    "render/air_over.comp",
    "render/water.comp",
    "render/bend.comp",
    "render/spheres.comp",
    "render/mirror.comp",
    "render/mirror_pick.comp",
    "render/mirror_calm.comp",
    "render/gather_smooth.comp",
    "render/gather.comp",
    "render/gather_calm.comp",
    "render/lamps_calm.comp",
    "render/fog.comp",
    "render/fog_sum.comp",
    "render/glass.comp",
    "render/glass_calm.comp",
    "render/lamps.comp",
    "render/probe_pick.comp",
    "render/probe_trace.comp",
    "render/probe_join.comp",
    "render/asked.comp",
    "render/cull.comp",
    "render/pyramid.comp",
    "render/surface.comp",
    "render/marks.comp",
    "render/sky.comp",
    "render/clouds.comp",
    "render/cloud_noise.comp",
    "render/cloud_shade.comp",
    "render/ripples.comp",
    "render/half.comp",
    "render/dark.comp",
    "render/light.comp",
    "render/steady.comp",
    "render/bloom.comp",
    "render/finish.comp",
    "render/meter.comp",
    "render/seen.comp",
    "render/seen_flat.comp",
    "render/seen_list.comp",
    "render/plant_impostor_cull.comp",
];

/// Clusters to draw: a header for the indirect command, then pairs of instance and cluster.
struct Lists {
    /// How many clusters fit.
    room: u32,
    /// The camera's two passes, then one for each cascade.
    drawn: Vec<Buffer>,
    later: Buffer,
    /// For each view, the parts of large things that need a look at their clusters.
    large: Vec<Buffer>,
}

pub struct Renderer {
    /// Older cards draw clusters and plants corner by corner instead.
    has_mesh_shader: bool,
    pub book: Book,
    /// Where shapes and pictures come from.
    pub library: Library,
    /// Waits until everything is loaded, so that no picture has gaps. Games that people play go on meanwhile.
    pub waits: bool,
    /// Only half of the rays that look for light.
    pub spares: bool,
    /// Steps down from what this computer should manage, because it doesn't: a lower level on a graphics card, simpler shapes,
    /// shadows and smoke where the processor paints. Only where the player left the choice to the game.
    pub less: u32,
    /// One of the things that make up a picture, shown alone: its number among `PART_` in frame.glsl, or 0 for all.
    /// Pictures of windows and films have all of them.
    pub part: u32,
    /// Somebody will ask whose each pixel of the next picture is. The plain way writes that down only then.
    pub tells_owners: bool,
    /// What earlier frames showed was another part.
    pub(crate) is_fresh: bool,
    chosen: Option<Chosen>,
    /// The pixel that somebody wants to know all about, and where the GPU writes that to.
    pub(crate) asked: Option<([i32; 2], u64)>,
    weather: Weather,
    pub(crate) maps: crate::assets::Maps,
    pub(crate) textures: Textures,
    /// What is wrong with files that are in use.
    pub troubles: Vec<String>,
    /// Uploaded models by their names.
    pub(crate) stocks: BTreeMap<String, Stock>,
    /// Goes up when one of them is replaced.
    pub(crate) stock_changes: u64,
    bends: Bends,
    /// Another way to draw, from when it is used.
    pub(crate) plain: Option<crate::plain::Plain>,
    /// The plain way without a driver: the processor fills every pixel itself.
    pub(crate) paints: bool,
    pub(crate) pictures: crate::paint_pictures::PaintPictures,
    pub(crate) pages: crate::paint_pictures::PaintPages,
    pub(crate) surfaces: crate::surfaces::Surfaces,
    pub(crate) surfaces_on_card: crate::surfaces_card::SurfacesOnCard,
    /// The bones of one thing.
    /// Figures that the processor turns.
    figures: crate::plain_bend::Figures,
    poses: [Pose; 2],
    lists: Option<Lists>,
    rays: Rays,
    cells: Cells,
    marks: Marks,
    skies: Skies,
    shadows: Image,
    sun_squares: crate::camera::SunSquares,
    /// Clusters looked at in the last frame.
    pub clusters: u32,
    /// Whose each instance of the last frame was.
    pub drawn: Vec<Entity>,
    /// Sprites and words of the last frame.
    pub(crate) flats: Flats,
    pub(crate) flat_list: u64,
    /// Words to put on top of the next pictures.
    pub tags: Vec<Tag>,
    /// Window-resolution UI overlay drawn after all post-processing passes.
    pub overlay: Option<crate::overlay::UiOverlay>,
    pub(crate) letters: Letters,
    pub(crate) white: Image,
    /// 512 by 512 random numbers, see ground.glsl.
    pub(crate) dice: Image,
    pub(crate) effects: Effects,
    airs: crate::air::Airs,
    waters: crate::water::Waters,
    grounds: crate::ground::Grounds,
    plants: Plants,
    soft: crate::soft::Softs,
    plant_atlases: Option<PlantAtlasPaths>,
    impostor_atlas: Option<ImpostorAtlas>,
    foliage_pixels: Option<FoliagePixels>,
    painting: Beside<Result<(PlantAtlasPaths, Option<FoliagePixels>)>>,
    baking: Beside<Result<Option<ImpostorAtlas>>>,
    pub(crate) has_effects: bool,
    /// The last frame's data, while its commands are recorded.
    pub(crate) frame: u64,
    /// Milliseconds that new models took in the last picture.
    pub(crate) stocking: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CullPush {
    frame: u64,
    list: u64,
    later: u64,
    large: u64,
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

/// A number that looks like chance.
pub(crate) fn stirred(i: u32) -> u32 {
    let mut h = i.wrapping_add(1).wrapping_mul(0x9e37_79b1);
    h = (h ^ (h >> 15)).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AskedPush {
    frame: u64,
    probes: u64,
    to: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MirrorPush {
    frame: u64,
    picked: u64,
    to: u32,
    pass: u32,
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
    /// Takes away so much of the colours.
    grey: f32,
}

/// What glows in a file is as bright as sunlit white at a strength of 1.
pub(crate) const SHINE: f32 = 5.0;

fn groups(size: [u32; 2]) -> [u32; 3] {
    [size[0].div_ceil(8), size[1].div_ceil(8), 1]
}

fn level_size(size: [u32; 2], level: u32) -> [u32; 2] {
    size.map(|n| (n >> level).max(1))
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LensPush<const N: usize> {
    frame: u64,
    to: [u32; N],
    number: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DrawnPush {
    frame: u64,
    to: u32,
    bands: f32,
    line: f32,
    ink: Vec3,
}

/// Numbers of what is mixed into the runs of flat things: bands come after the slices of particles.
const TRAILS: u32 = 1 << 16;
const FLAMES: u32 = 1 << 20;

#[repr(C)]
#[derive(Clone, Copy)]
struct FocusPush {
    frame: u64,
    to: [u32; 3],
    number: [f32; 2],
    unsharp: u32,
}

const COMPUTE_TO_COMPUTE: (u64, u64) = (Commands::COMPUTE, Commands::COMPUTE);

/// From how far the shadows of leaves are those of triangles, in metres.
const EXACT_LEAVES: f32 = 24.0;

/// How long one picture may take to put new models on the GPU.
const STOCK_TIME: Duration = Duration::from_millis(2);

impl Renderer {
    /// Retires all device resources after the last frame using them.
    pub fn destroy(self, gpu: &mut Gpu) {
        self.book.destroy(gpu);
        self.maps.destroy(gpu);
        self.textures.destroy(gpu);
        self.bends.destroy(gpu);
        for stock in self.stocks.into_values() {
            stock.destroy(gpu);
        }
        if let Some(lists) = self.lists {
            for buffer in lists.drawn.iter().chain([&lists.later]) {
                gpu.destroy_buffer(buffer);
            }
        }
        self.effects.destroy(gpu);
        self.airs.destroy(gpu);
        self.waters.destroy(gpu);
        self.weather.destroy(gpu);
        self.grounds.destroy(gpu);
        self.plants.destroy(gpu);
        self.soft.destroy(gpu);
        self.letters.destroy(gpu);
        self.surfaces_on_card.destroy(gpu);
        if let Some(overlay) = self.overlay {
            overlay.destroy(gpu);
        }
        gpu.destroy_image(&self.white);
        gpu.destroy_image(&self.dice);
        self.rays.destroy(gpu);
        if let Some(plain) = self.plain {
            plain.destroy(gpu);
        }
        self.skies.destroy(gpu);
        gpu.destroy_image(&self.shadows);
    }

    pub fn new(gpu: &mut Gpu, shaders: &Path) -> Result<Renderer> {
        const CLUSTERS: &[Format] = &[Format::Rg32u];
        const PLANTS: &[Format] = &[Format::Rgba8, Format::Rgba16f, Format::Rgba16f, Format::Rgba16f];
        let has_mesh_shader = gpu.has_mesh_shader;
        let solid: [(&'static str, &[&'static str], &[Format]); 6] = if has_mesh_shader {
            [
                ("clusters", &["render/cluster.mesh", "render/cluster.frag"], CLUSTERS),
                ("clusters with holes", &["render/cluster_holed.mesh", "render/cluster_holed.frag"], CLUSTERS),
                ("shadows", &["render/shadow.mesh"], &[]),
                ("shadows with holes", &["render/shadow_holed.mesh", "render/shadow_holed.frag"], &[]),
                ("grass", &["render/plant_grass.mesh", "render/plant_grass.frag"], PLANTS),
                ("impostors", &["render/plant_impostor.mesh", "render/plant_impostor.frag"], PLANTS),
            ]
        } else {
            [
                ("clusters", &["render/cluster.vert", "render/cluster_vs.frag"], CLUSTERS),
                ("clusters with holes", &["render/cluster_holed.vert", "render/cluster_holed_vs.frag"], CLUSTERS),
                ("shadows", &["render/shadow.vert"], &[]),
                ("shadows with holes", &["render/shadow_holed.vert", "render/shadow_holed_vs.frag"], &[]),
                ("grass", &["render/plant_grass.vert", "render/plant_grass.frag"], PLANTS),
                ("impostors", &["render/plant_impostor.vert", "render/plant_impostor.frag"], PLANTS),
            ]
        };
        const LIGHT: &[Format] = &[Format::Rgba16f];
        let mixed: [(Named, How); 6] = [
            (("flat in the world", &["render/flat.vert", "render/flat.frag"], LIGHT), How::Mixed),
            (("trails", &["render/trail.vert", "render/trail.frag"], LIGHT), How::Mixed),
            (("flames", &["render/flame.vert", "render/flame.frag"], LIGHT), How::Mixed),
            (("flying water", &["render/spray.vert", "render/spray.frag"], LIGHT), How::Added),
            (("pictures on the screen", &["render/screen.vert", "render/screen_picture.frag"], &[Format::Rgba8]), How::Mixed),
            (("words on the screen", &["render/screen.vert", "render/screen_word.frag"], &[Format::Rgba8]), How::Mixed),
        ];
        let drawings: Vec<_> = solid.into_iter().map(|d| (d, How::Solid)).chain(mixed).chain(crate::plain::DRAWINGS).collect();
        let compute: Vec<_> = COMPUTE.into_iter().chain(crate::plain::COMPUTE).collect();
        // On a processor most scenes are drawn in the plain way, and it would take seconds to compile what that never uses.
        let is_processor = gpu.is_processor;
        let book = Book::open(gpu, shaders, &compute, &drawings, &|name| is_processor && !crate::plain::needs(name))?;
        let skies = Skies::new(gpu)?;
        // Rays need none, except that a world with nothing in it has no rays.
        let wide = if gpu.has_ray_query { 1 } else { SHADOW_SIZE * 2 };
        let shadows = gpu.image(&ImageDesc { width: wide, height: wide, format: Format::Depth, target: true, ..Default::default() })?;
        let white = gpu.image(&ImageDesc { width: 1, height: 1, ..Default::default() })?;
        let dice = gpu.image(&ImageDesc { width: 512, height: 512, format: Format::R8, ..Default::default() })?;
        let thrown: Vec<u8> = (0..512 * 512).map(|i: u32| (stirred(i) >> 24) as u8).collect();
        gpu.now(|c| {
            c.write_image(&white, 0, 0, &[255; 4])?;
            c.write_image(&dice, 0, 0, &thrown)
        })?;
        let (letters, effects) = (Letters::new(gpu)?, Effects::new(gpu)?);
        Ok(Renderer { rays: Rays::default(), cells: Cells::default(), marks: Default::default(), flats: Flats::default(), flat_list: 0, tags: Vec::new(), overlay: None, letters, white, dice, effects, airs: Default::default(), waters: Default::default(), weather: Default::default(), grounds: Default::default(), plants: Plants::default(), soft: Default::default(), plant_atlases: None, impostor_atlas: None, foliage_pixels: None, painting: Default::default(), baking: Default::default(), has_effects: false, library: Default::default(), waits: true, spares: false, less: 0, part: 0, tells_owners: false, is_fresh: false, chosen: None, asked: None, maps: Default::default(), textures: Default::default(), troubles: Vec::new(), stocks: BTreeMap::new(), stock_changes: 0, stocking: 0.0, bends: Default::default(), plain: None, paints: false, pictures: Default::default(), pages: Default::default(), surfaces: Default::default(), surfaces_on_card: Default::default(), figures: Default::default(), poses: Default::default(), book, lists: None, skies, shadows, sun_squares: Default::default(), clusters: 0, drawn: Vec::new(), frame: 0, has_mesh_shader })
    }

    /// What is left of broken trees.
    fn show_logs(&mut self, kept: &mut Kept, felled: &[Felled], bark: [u32; 4], owner: Entity, part: f32) {
        let mut logs = felled.iter().filter(|f| f.is_broken).flat_map(|f| &f.parts).peekable();
        let Some(mesh) = self.stocks.get("cylinder").and_then(|s| s.meshes.first()).filter(|_| logs.peek().is_some() && bark[0] != 0) else { return };
        let look = MaterialData { images: bark, color: Vec4::new(0.86, 0.78, 0.70, 1.0), roughness: 1.0, cutoff: 0.4, repeat: Vec2::new(1.0, 2.0), ..Default::default() };
        let (material, number) = (kept.plant_material(("log", 0), || look), kept.push_mesh(mesh.data));
        for log in logs {
            let scale = Vec3::new(log.radius, log.half, log.radius) * 2.0;
            let [now, before] = log.at(part).map(|(position, rotation)| rows(&Affine { position, rotation, scale }.matrix()));
            let shown = Instance { rows: now, before, mesh: number, material, entity: owner.index, size: log.half * 2.0, ..Default::default() };
            let index = kept.push(shown, owner, mesh.part.cluster_count);
            if let Some(structure) = mesh.structure {
                self.rays.add_still_mat(structure, now, index, &look);
            }
        }
    }

    /// Uploads what the scene shows and isn't there yet, or has changed.
    fn stock_up(&mut self, c: &mut Commands, scene: &Scene) -> Result<()> {
        let started = Instant::now();
        self.library.poll();
        // One that may be needed soon goes to the GPU before something breaks.
        let ahead = self.library.next_ahead();
        let mut plant_names: Vec<String> = Vec::new();
        self.library.plants(|plan| {
            for item in &plan.items {
                if !plant_names.iter().any(|n| n == item.shape_name) {
                    plant_names.push(item.shape_name.to_string());
                }
            }
            if plan.felled.iter().any(|f| f.is_broken) {
                plant_names.push("cylinder".into());
            }
            if !plan.impostors.is_empty() && !plan.style_simple {
                for sp in IMP_NAMES {
                    let n = format!("plant_{sp}_1");
                    if !plant_names.iter().any(|x| x == &n) {
                        plant_names.push(n);
                    }
                }
            }
        });
        let mut has_new = false;
        self.library.set_paints(self.is_plain());
        for name in scene.things.shapes.iter().chain(&self.library.broken_shapes()).chain(&ahead).chain(&plant_names) {
            let model = match self.library.get(name, self.waits) {
                Ok(Some(model)) => model,
                Ok(None) => continue,
                Err(why) => {
                    if !name.is_empty() && !self.troubles.contains(&why) {
                        self.troubles.push(why);
                    }
                    continue;
                }
            };
            if self.stocks.get(name).is_some_and(|s| std::sync::Arc::ptr_eq(&s.model, &model)) {
                continue;
            }
            // It shows up a few pictures later rather than holding this one up.
            if self.is_plain() && !self.waits && !self.library.has_leans(&model) {
                continue;
            }
            let is_tree = name.starts_with("plant_") && !name.starts_with("plant_simple") && !name.starts_with("plant_flower");
            let stock = if self.is_plain() { Stock::lean(model) } else { Stock::upload(c, model, is_tree, |look| is_tree && look.waxy > 0.35 || look.alpha_mode == 1 && look.sway > 0.0)? };
            has_new = true;
            if let Some(old) = self.stocks.insert(name.clone(), stock) {
                old.destroy(c.gpu);
                self.stock_changes += 1;
            }
            // A whole forest that comes into view at once would hold up the picture. The rest comes with the next ones.
            if !self.waits && started.elapsed() > STOCK_TIME {
                break;
            }
        }
        if has_new {
            self.clear_out(c.gpu, scene);
        }
        Ok(())
    }

    /// Forgets shapes that nobody has shown for a while: whoever tries a hundred of them for a chair leaves many behind.
    fn clear_out(&mut self, gpu: &mut Gpu, scene: &Scene) {
        const MOST: usize = 64;
        const MOST_BYTES: usize = 128 << 20;
        let broken = self.library.broken_shapes();
        let is_used = |name: &String| {
            scene.things.shapes.contains(name) || broken.contains(name) || name.starts_with("plant_")
        };
        let old: Vec<String> = self.stocks.keys().filter(|n| !is_used(n)).cloned().collect();
        let bytes: usize = old.iter().map(|n| self.stocks[n].model.cooked.size()).sum();
        if old.len() <= MOST && bytes <= MOST_BYTES {
            return;
        }
        old.iter().filter_map(|n| self.stocks.remove(n)).for_each(|s| s.destroy(gpu));
        self.stock_changes += 1;
        self.library.forget(&old);
    }

    /// Half the size of a shape at scale 1, for physics and for editing.
    pub fn half_size(&self, name: &str) -> Option<aero_math::Vec3> {
        let (least, most) = self.stocks.get(name)?.model.bounds();
        Some((most - least) * 0.5)
    }

    /// Another number whenever images of materials arrived, changed or went.
    pub(crate) fn image_changes(&self) -> u64 {
        self.textures.changes + self.pictures.changes
    }

    /// Sets the GPU memory budget for streamed material textures in bytes.
    pub fn set_texture_budget(&mut self, bytes: u64) {
        self.textures.set_budget_bytes(bytes);
    }

    /// Returns `(resident_bytes, StreamStats)` for streamed material textures.
    pub fn texture_stats(&self) -> (u64, aero_assets::StreamStats) {
        (self.textures.resident_bytes(), self.textures.streamer_stats())
    }

    /// The scene's material with its images, or that of the file of the model with this name if nobody has chosen
    /// another. Also whether it has any images.
    pub(crate) fn material(&mut self, scene: &Scene, (chosen, _, own): (u32, u32, u32), name: &str) -> (MaterialData, bool) {
        let mut out = scene.things.materials[chosen as usize];
        if let (Some(tint), Some(stock)) = (scene.things.tints[chosen as usize], self.stocks.get(name).filter(|_| is_forest_plant(name))) {
            let look = stock.model.cooked.materials().get(own as usize).copied().unwrap_or_default();
            // Their pictures belong to the forest, and come at once.
            let plain = MaterialData { color: Vec4::ONE, roughness: 0.9, repeat: Vec2::ONE, ..Default::default() };
            let mut own = plant_look(name, &look, false, self.plants.images(), 0).unwrap_or(plain);
            own.color = own.color * tint;
            if own.flags & HOLES != 0 {
                own.sway = -0.6;
            }
            return (own, true);
        }
        // Pieces look like the whole outside, and like their stuff where they broke.
        if name.starts_with("broken ") {
            out.flags |= RAW;
        }
        let stock = self.stocks.get_mut(name);
        let tint = scene.things.tints[chosen as usize];
        let (library, waits) = (&self.library, self.waits);
        // Pictures are made from the files the first time, which takes a while.
        let start = Instant::now();
        let when_done = |mut ask: Box<dyn FnMut() -> [PictureFile; 4] + '_>| loop {
            let files = ask();
            if !waits || !files.contains(&PictureFile::Waiting) || start.elapsed() > Duration::from_secs(120) {
                return files;
            }
            std::thread::sleep(Duration::from_millis(1));
            library.poll();
        };
        let files = match (tint, stock) {
            (Some(tint), Some(stock)) if (own as usize) < stock.pictures.len() => {
                let m = stock.model.cooked.materials()[own as usize];
                // What is painted takes the colour itself, and all that isn't painted on such a thing keeps its own.
                let is_paint = |name: &str| name.starts_with("car_paint") || name == "paint";
                let has_paint = tint != Vec4::ONE && stock.model.cooked.materials().iter().any(|m| is_paint(stock.model.cooked.string(m.name)));
                out.color = match has_paint {
                    true if is_paint(stock.model.cooked.string(m.name)) => tint,
                    true => Vec4::from_array(m.base_color),
                    false => Vec4::from_array(m.base_color) * tint,
                };
                out.shine = Vec3::from_array(m.emissive) * (m.emissive_strength * SHINE);
                (out.roughness, out.metal, out.cutoff) = (m.roughness, m.metallic, m.alpha_cutoff);
                out.clear = m.transmission;
                (out.coat, out.coat_rough, out.fuzz, out.waxy) = (m.clearcoat, m.clearcoat_roughness.clamp(0.045, 0.3), m.fuzz, m.waxy);
                out.sway = m.sway;
                out.flags |= match m.alpha_mode {
                    1 => HOLES,
                    2 => THIN,
                    _ => 0,
                };
                let known = &mut stock.pictures[own as usize];
                if known.as_ref().is_none_or(|k| k.contains(&PictureFile::Waiting)) {
                    *known = Some(when_done(Box::new(|| library.material(name, own))));
                }
                known.clone().unwrap_or_default()
            }
            _ => {
                let image = &scene.things.images[chosen as usize];
                if image.is_empty() {
                    return (out, false);
                }
                let files = if let Some(recipe) = image.strip_prefix("paint:") {
                    when_done(Box::new(|| library.paint(recipe, aero_assets::paint_tex::DEFAULT_PAINT_SIZE)))
                } else {
                    when_done(Box::new(|| library.image(image)))
                };
                if files[2] != PictureFile::None {
                    (out.roughness, out.metal) = (1.0, 1.0);
                }
                files
            }
        };
        for (number, file) in out.images.iter_mut().zip(&files) {
            *number = if self.paints { 0 } else { self.textures.number(file) };
            if let PictureFile::Broken(why) = file {
                if !self.troubles.contains(why) {
                    self.troubles.push(why.clone());
                }
            }
        }
        if self.paints {
            // Of all of them it takes only the colours.
            out.images[0] = self.pictures.number(&files[0]);
        }
        if self.pictures.has_holes(&files[0]) || self.textures.has_holes(&files[0]) {
            out.flags |= HOLES;
        }
        (out, files.iter().any(|f| *f != PictureFile::None))
    }

    /// All looks of ground: those of entities called `ground-grass` and so on, or painted BC7/BC5 defaults.
    fn looks(&mut self, scene: &Scene, kind: u32) -> [MaterialData; LAYERS] {
        let palette = looks_for(kind);
        std::array::from_fn(|i| match scene.things.looks_of_ground[i] {
            Some(chosen) => self.material(scene, (chosen, NONE_U32, NONE_U32), "").0,
            None => {
                let (name, fallback_color, fallback_rough) = palette[i];
                let Some((recipe, repeat)) = aero_assets::paint_tex::default_ground_recipe(name) else {
                    return MaterialData { color: fallback_color.extend(1.0), roughness: fallback_rough, repeat: Vec2::ONE, ..Default::default() };
                };
                let (library, waits) = (&self.library, self.waits);
                let start = Instant::now();
                let files = loop {
                    let files = library.paint(recipe, aero_assets::paint_tex::DEFAULT_PAINT_SIZE);
                    if !waits || !files.contains(&PictureFile::Waiting) || start.elapsed() > Duration::from_secs(120) {
                        break files;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                    library.poll();
                };
                if files[0..3].iter().any(|f| !matches!(f, PictureFile::Ready(_))) {
                    return MaterialData { color: fallback_color.extend(1.0), roughness: fallback_rough, repeat: Vec2::ONE, ..Default::default() };
                }
                let mut out = MaterialData { color: biome_tint(kind, i).extend(1.0), roughness: 1.0, metal: 1.0, repeat: Vec2::splat(repeat), ..Default::default() };
                for (number, file) in out.images.iter_mut().zip(&files) {
                    *number = self.textures.number(file);
                }
                out
            }
        })
    }

    fn make_lists(&mut self, gpu: &mut Gpu, count: u32) -> Result<()> {
        if self.lists.as_ref().is_some_and(|l| l.room >= count) {
            return Ok(());
        }
        if let Some(old) = self.lists.take() {
            old.drawn.iter().chain(&old.large).chain([&old.later]).for_each(|b| gpu.destroy_buffer(b));
        }
        let room = count.next_power_of_two().max(4096);
        let mut list = || gpu.buffer(64 + room as u64 * 8, Memory::Gpu);
        let drawn = (0..2 + CASCADES).map(|_| list()).collect::<Result<Vec<_>>>()?;
        let later = list()?;
        let large = (0..1 + CASCADES).map(|_| gpu.buffer(16 + room as u64 * 4, Memory::Gpu)).collect::<Result<Vec<_>>>()?;
        self.lists = Some(Lists { room, drawn, later, large });
        Ok(())
    }

    /// Draws the scene into `targets.output`. `part` is how far it is between the last two ticks, `seconds` how
    /// long the last frame took.
    pub fn draw(&mut self, c: &mut Commands, targets: &mut Targets, scene: &Scene, eye: &Eye, part: f32, seconds: f32) -> Result<()> {
        let mut kept = std::mem::take(&mut targets.kept);
        let done = self.draw_kept(c, targets, &mut kept, scene, eye, part, seconds);
        if done.is_err() {
            kept.spoil();
        }
        targets.kept = kept;
        done
    }

    /// Adds what needs work in each picture: things that bend, play a clip or lie in pieces, and the ground.
    pub(crate) fn add_lively(&mut self, c: &mut Commands, kept: &mut Kept, scene: &Scene, part: f32, sight: &Sight, own_shift: Vec3, pool: Option<&aero_jobs::Pool>) -> Result<()> {
        (self.bends.is_exact, self.bends.hurries) = (self.waits, self.spares || !c.gpu.is_fast);
        for index in kept.lively() {
            let Some(item) = scene.things.get(index) else { continue };
            let broken = self.library.with_broken(item.entity, |b| (b.shape.clone(), b.pieces(part).collect::<Vec<_>>()));
            let broken = broken.filter(|b| self.stocks.contains_key(&b.0));
            // Nobody holds the joints of a ragdoll but physics.
            let ragdoll = match broken {
                Some(_) => None,
                None => self.library.with_ragdoll(item.entity, |r| r.pieces(part).collect::<Vec<_>>()),
            };
            let name = broken.as_ref().map_or(&scene.things.shapes[item.shape as usize], |b| &b.0);
            let Some(mut place) = self.library.child_place(item.entity, part).or_else(|| scene.place(item.entity, part)) else { continue };
            if own_shift != Vec3::ZERO && (Some(item.entity) == scene.own || scene.held.contains(&item.entity)) {
                place.position += own_shift;
            }
            let Some(stock) = self.stocks.get(name) else { continue };
            let model = stock.model.clone();
            let shape = if broken.is_some() { kept.other_shape(name) } else { item.shape };
            let mut posed_trs = Vec::new();
            let mut posed_weights = Vec::new();
            let has_posed = if broken.is_some() || ragdoll.is_some() {
                false
            } else {
                self.library
                    .with_pose(item.entity, |p| {
                        p.sample(part, &mut posed_trs, &mut posed_weights);
                        p.is_world
                    })
                    .map(|is_world| {
                        model.rig.apply_posed(&model.cooked, &mut self.poses[0], &posed_trs, &posed_weights, is_world);
                        true
                    })
                    .unwrap_or(false)
            };
            if !has_posed {
                let playing = item.animation.as_ref().and_then(|(clip, time)| {
                    let mut clip_of = |name: &str| {
                        let clip = model.clip(name);
                        if clip.is_none() {
                            self.troubles.push(model.no_clip(&scene.things.shapes[item.shape as usize], name));
                        }
                        clip
                    };
                    if let Some(request) = &item.pending {
                        clip_of(request);
                    }
                    let before = item.outgoing.as_ref().and_then(|(name, time, done)| Some((clip_of(name)?, *time, *done)));
                    let clip = clip_of(clip)?;
                    // Between two ticks clips are as far as everything else that moves.
                    let (length, now) = (model.cooked.clips()[clip].duration, time - (1.0 - part) * scene.dt * item.rate);
                    let is_inside = (0.0..=length).contains(&now);
                    let now = if is_inside { now } else if item.repeats && length > 0.0 { now.rem_euclid(length) } else { now.clamp(0.0, length.max(0.0)) };
                    Some(Playing { clip, time: now, before })
                });
                let [pose, other] = &mut self.poses;
                match playing {
                    Some(playing) => model.rig.evaluate(&model.cooked, playing, pose, other),
                    None => model.rig.rest(&model.cooked, pose),
                }
            }
            let mut entity = place.matrix();
            if let Some((_, pieces)) = &broken {
                // Each piece has its own place in the world.
                entity = Mat4::IDENTITY;
                self.poses[0].world.iter_mut().skip(1).zip(pieces).for_each(|(to, from)| *to = *from);
            } else if let Some(bones) = &ragdoll {
                if model.rig.apply_world_joints(&model.cooked, &mut self.poses[0], bones) {
                    entity = Mat4::IDENTITY;
                }
            }
            let count = stock.meshes.len() as u32;
            let mut rows_now: Vec<Rows> = Vec::with_capacity(count as usize);
            for number in 0..count {
                let mesh = &self.stocks[name].meshes[number as usize];
                let has_bones = mesh.joints != 0 && mesh.part.skin_index != NONE_U32;
                let matrix = if has_bones { entity } else { entity * self.poses[0].world[mesh.part.node_index as usize] };
                let now = rows(&matrix);
                let before = if broken.is_some() { None } else { kept.before(item.entity, number, count) };
                rows_now.push(now);
                let clusters = mesh.part.cluster_count;
                if clusters == 0 {
                    continue;
                }
                let own = mesh.part.material_index;
                let bends = mesh.bends() || mesh.part.skin_index != NONE_U32;
                let (mesh_number, bent) = if let Some(lean) = mesh.lean.as_ref().filter(|_| bends) {
                    let shape = self.figures.add(kept.shapes.len(), &self.stocks[name], mesh, lean, &self.poses[0], &matrix, sight);
                    (kept.push_shape(shape), None)
                } else if mesh.bends() {
                    let (data, is_new) = self.bends.add(c, &self.stocks[name], number, item.entity, &self.poses[0], &matrix, sight)?;
                    (kept.push_mesh(data), Some(BentPart { vertices: data.hits, is_new, is_loose: broken.is_some() }))
                } else {
                    (kept.mesh(shape, number), None)
                };
                let material = kept.material(self, scene, source_of(scene, item.material, shape, own));
                let size = [matrix.x, matrix.y, matrix.z].iter().map(|a| a.xyz().length()).fold(0.0, f32::max);
                let new = Instance { rows: now, before: before.unwrap_or(now), mesh: mesh_number, material, entity: item.entity.index, size, flags: (kept.data_of(material).flags & crate::data::PROFILE) | if item.is_still { STILL } else { 0 }, sway: kept.data_of(material).sway };
                let instance = kept.push(new, item.entity, clusters);
                self.rays.add(&self.stocks[name].meshes[number as usize], bent, number, item.entity, now, instance, kept.data_of(material));
            }
            kept.remember(item.entity, &rows_now);
        }
        match pool {
            Some(pool) => self.figures.turn(pool, &mut kept.shapes),
            None if self.figures.has_work() => self.figures.turn(&aero_jobs::Pool::new(1), &mut kept.shapes),
            None => {}
        }
        Ok(())
    }

    /// The game's surfaces as the shaders get them. None if it has none or the player doesn't want any.
    pub(crate) fn sheets_on_card(&mut self, c: &mut Commands, scene: &Scene) -> Result<Vec<SheetData>> {
        self.troubles.extend(self.surfaces.follow(self.library.folder()));
        if scene.graphics.is_some_and(|g| g.surfaces == 0) {
            return Ok(Vec::new());
        }
        let has_bumps = self.chosen.is_none_or(|k| !k.is_plain && !k.is_simple());
        self.surfaces_on_card.follow(c, &self.surfaces, has_bumps)?;
        Ok(self.surfaces_on_card.list.clone())
    }

    /// Whether the next picture of this scene will be drawn in the plain way, which needs no other pictures before it.
    pub(crate) fn is_quick(&self, gpu: &Gpu, scene: &Scene) -> bool {
        Chosen::of(scene.graphics, gpu, self.less).is_plain && self.part <= crate::told::BRIGHT && self.asked.is_none()
    }

    pub(crate) fn is_plain(&self) -> bool {
        self.chosen.is_some_and(|k| k.is_plain)
    }

    fn is_simple(&self) -> bool {
        self.chosen.is_some_and(|k| k.is_simple())
    }

    /// Texels along one square of shadows.
    fn side(&self, targets: &Targets) -> u32 {
        let side = shadow_side(targets.size[1]);
        if self.is_simple() { side.min(SHADOW_SIZE / 2) } else { side }
    }

    /// Follows the player's settings.
    fn choose(&mut self, c: &mut Commands, targets: &mut Targets, kept: &mut Kept, scene: &Scene) -> Result<()> {
        // Who asks for one of the things that make up a picture gets it from a way that has them.
        let chosen = Chosen { is_plain: self.is_quick(c.gpu, scene), ..Chosen::of(scene.graphics, c.gpu, self.less) };
        if self.chosen != Some(chosen) {
            if self.is_plain() != chosen.is_plain {
                // Each has the models as it needs them.
                std::mem::take(&mut self.stocks).into_values().for_each(|s| s.destroy(c.gpu));
                self.stock_changes += 1;
                targets.cut();
            }
            if !chosen.is_plain {
                self.book.complete(c.gpu)?;
                self.book.choose(c.gpu, chosen.traces, chosen.is_simple())?;
            }
            c.gpu.traces = chosen.traces;
            self.chosen = Some(chosen);
        }
        self.paints = chosen.is_plain && c.gpu.is_processor;
        if chosen.is_plain {
            kept.suit(false);
            return Ok(());
        }
        targets.complete(c.gpu)?;
        if !chosen.traces && self.shadows.desc.width == 1 {
            let new = c.gpu.image(&ImageDesc { width: SHADOW_SIZE * 2, height: SHADOW_SIZE * 2, format: Format::Depth, target: true, ..Default::default() })?;
            c.gpu.destroy_image(&std::mem::replace(&mut self.shadows, new));
            self.sun_squares = Default::default();
        }
        self.spares |= chosen.spares;
        self.plants.grass.less = 1.0 - chosen.grass;
        self.plants.nearer = if chosen.is_simple() { 0.5 } else { 0.0 };
        if kept.suit(chosen.traces) {
            targets.cut();
        }
        Ok(())
    }

    fn draw_kept(&mut self, c: &mut Commands, targets: &mut Targets, kept: &mut Kept, scene: &Scene, eye: &Eye, part: f32, seconds: f32) -> Result<()> {
        self.troubles = self.library.troubles();
        self.choose(c, targets, kept, scene)?;
        self.flats = Flats::default();
        self.maps.forget_changed(c);
        let start = Instant::now();
        self.stock_up(c, scene)?;
        self.stocking = start.elapsed().as_secs_f32() * 1e3;
        if self.is_plain() {
            return self.draw_plain(c, targets, kept, scene, eye, part, seconds);
        }
        let size = Vec2::new(targets.size[0] as f32, targets.size[1] as f32);
        let output = Vec2::new(targets.output_size[0] as f32, targets.output_size[1] as f32);
        if targets.last_eye.as_ref().is_some_and(|prev|eye.cuts_from(prev)) {
            targets.cut();
        }
        let shift = jitter(targets.frames);
        let steady = eye.matrix(size, Vec2::ZERO);
        let matrix = eye.matrix(size, shift);
        let steady_before = if targets.frames == 0 { steady } else { targets.before };

        // What there is to draw.
        kept.follow(self, scene, part, targets.frames == 0);
        let seen = view(matrix, matrix, eye.place.position, eye.camera.flat == 0.0, eye.detail(size));
        // With rays, no shadows are drawn.
        let texel = (!c.gpu.traces).then(|| cascades(eye, Vec3::Y, self.side(targets))[0].2);
        let sight = Sight { eye: seen.eye, detail: seen.detail, is_flat: seen.is_flat != 0, near: eye.camera.near, planes: std::array::from_fn(|i| seen.planes[i]), texel };
        let neck = scene.own_neck(eye, part);
        self.add_lively(c, kept, scene, part, &sight, neck.map_or(Vec3::ZERO, |n| n.1), None)?;
        let library = self.library.clone();
        let (squares, whose, ground_kind, ground_height, reach) = library.ground(|plan| {
            Ok::<_, String>((self.grounds.step(c, plan)?, plan.entity, plan.kind, plan.max_height, plan.reach))
        })?;
        let has_ground = !squares.is_empty();
        if has_ground {
            let sun_way = scene.sun(part).way;
            let canopy = library.plants(|plan| self.plants.update_canopy(c, plan, eye.place.position, sun_way))?;
            let mut looks = self.looks(scene, ground_kind).to_vec();
            looks.push(whole_material_with_params(kept.first_look(), ground_kind, ground_height, canopy));
            let whole = kept.look(&looks) + LAYERS as u32;
            let first = kept.instance_count();
            self.grounds.trace(&mut self.rays, first, &squares);
            for square in squares {
                let mesh = kept.push_mesh(square.data);
                kept.push(Instance { mesh, material: whole, ..square.instance }, whose, square.clusters);
            }
        }
        // Push scattered trees, bushes, stones, and flowers with leaf atlases, wind sway, and still rays.
        let now_s = (scene.seconds + (part as f64 - 1.0) * scene.dt as f64) as f32;
        let prev_s = (scene.seconds + (part as f64 - 2.0) * scene.dt as f64) as f32;
        let wind = scene.sky.wind;
        let eye_pos = eye.place.position;
        let (plant_owner, plant_items, plant_simple, has_impostors, felled) =
            library.plants(|plan| (plan.entity, plan.items.clone(), plan.style_simple, !plan.impostors.is_empty(), plan.felled.clone()));
        let fallen: BTreeMap<[i32; 2], &Felled> = felled.iter().map(|f| (spot(f.stood.x, f.stood.z), f)).collect();
        let has_plant = !plant_items.is_empty() || scene.things.shapes.iter().any(|n| is_forest_plant(n));
        if (has_plant || has_impostors) && self.plant_atlases.is_none() {
            if let Some(folder) = library.folder() {
                let painted = self.painting.get(self.waits, || move || ensure_plant_atlases(&folder.join(".aero/cache")));
                match painted {
                    Some(Ok((paths, pixels))) => (self.foliage_pixels, self.plant_atlases) = (pixels, Some(paths)),
                    Some(Err(why)) => self.troubles.push(format!("leaves: {why}")),
                    None => {}
                }
            }
        }
        if has_impostors && !plant_simple && self.impostor_atlas.is_none() && self.plant_atlases.is_some() {
            if let Some(folder) = library.folder() {
                let models: Vec<_> = IMP_NAMES.iter().filter_map(|n| self.stocks.get(&format!("plant_{n}_1"))).map(|s| s.model.cooked.clone()).collect();
                // All of them, since a row without its tree would stay empty.
                if let Ok(models) = <[_; IMP_SPECIES]>::try_from(models) {
                    let leaves = &mut self.foliage_pixels;
                    let baked = self.baking.get(self.waits, || {
                        let leaves = leaves.take();
                        move || ensure_impostor_atlas(&folder.join(".aero/cache"), leaves.as_ref(), &models.each_ref().map(|m| Some(m.as_ref())))
                    });
                    match baked {
                        Some(Ok(baked)) => self.impostor_atlas = baked,
                        Some(Err(why)) => self.troubles.push(format!("far trees: {why}")),
                        None => {}
                    }
                }
            }
        }
        let (fol_ids, birch_ids) = match &self.plant_atlases {
            Some(pa) => self.plants.ensure_plant_images(c, pa)?,
            None => ([0; 4], [0; 4]),
        };
        let bark_ids = if has_plant || !felled.is_empty() {
            let files = library.paint("bark scale=2 seed=19", aero_assets::paint_tex::DEFAULT_PAINT_SIZE);
            self.plants.ensure_bark_images(c, &files)?
        } else {
            [0; 4]
        };
        let rock_ids = if has_plant {
            let files = library.paint("granite scale=2 seed=37 | dirt 0.18", aero_assets::paint_tex::DEFAULT_PAINT_SIZE);
            self.plants.ensure_rock_images(c, &files)?
        } else {
            [0; 4]
        };
        // Trees without the picture of their leaves would be white squares.
        if !plant_items.is_empty() && !self.painting.is_busy {
            let mut forms: BTreeMap<&'static str, Vec<PlantPart>> = BTreeMap::new();
            for item in &plant_items {
                let max_d = match item.shape_name {
                    "plant_flower_0" | "plant_flower_1" | "plant_flower_2" | "plant_stone" => 58.0,
                    s if s.starts_with("plant_bush") || s.starts_with("plant_simple_bush") => 96.0,
                    "plant_boulder" => 220.0,
                    _ if plant_simple => 240.0,
                    _ => 94.0 * (1.0 - self.plants.nearer),
                };
                let lies = if fallen.is_empty() { None } else { fallen.get(&spot(item.position.x, item.position.z)) };
                if lies.is_some_and(|f| f.is_broken) {
                    continue;
                }
                let d2 = (item.position - eye_pos).length_squared();
                if d2 > max_d * max_d {
                    continue;
                }
                let parts = forms.entry(item.shape_name).or_insert_with(|| {
                    self.stocks.get(item.shape_name).map_or_else(Vec::new, |stock| plant_parts(kept, item.shape_name, stock, plant_simple, [fol_ids, birch_ids, bark_ids, rock_ids], ground_kind))
                });
                if parts.is_empty() {
                    continue;
                }
                let (m_now, _) = wind_rows(item.position, item.yaw, item.scale, item.wind_sway, wind, now_s);
                let (m_old, _) = wind_rows(item.position, item.yaw, item.scale, item.wind_sway, wind, prev_s);
                let (m_still, _) = wind_rows(item.position, item.yaw, item.scale, 0.0, wind, now_s);
                let (mut now_rows, mut old_rows, mut still_rows) = (rows(&m_now), rows(&m_old), rows(&m_still));
                if let Some(log) = lies.and_then(|f| f.parts.first()) {
                    // The whole tree goes with its trunk, whose place is its middle.
                    let stand = Quat::from_axis_angle(Vec3::Y, item.yaw);
                    let all = log.at(part).map(|(at, turn)| Affine {
                        position: at - turn * Vec3::Y * log.half,
                        rotation: turn * stand,
                        scale: Vec3::splat(item.scale),
                    });
                    (now_rows, old_rows) = (rows(&all[0].matrix()), rows(&all[1].matrix()));
                    still_rows = now_rows;
                }
                let add_ray = d2 <= 64.0 * 64.0;
                for part in parts.iter() {
                    let inst = Instance {
                        rows: now_rows,
                        before: old_rows,
                        mesh: part.mesh,
                        material: part.material,
                        entity: plant_owner.index,
                        size: item.scale,
                        flags: if item.is_still { STILL } else { 0 },
                        sway: 0.0,
                    };
                    let inst_idx = kept.push(inst, plant_owner, part.clusters);
                    if add_ray {
                        if let (Some(st), Some(md)) = (part.structure, kept.try_data_of(part.material)) {
                            let md = *md;
                            match part.leaves {
                                Some(rough) => self.rays.add_leaves(st, part.cut, rough, still_rows, inst_idx, &md, d2 < EXACT_LEAVES * EXACT_LEAVES),
                                None => self.rays.add_still_mat(st, still_rows, inst_idx, &md),
                            }
                        }
                    }
                }
            }
        }
        self.show_logs(kept, &felled, bark_ids, plant_owner, part);
        c.zone("soft", |c| {
            self.soft.step(c, kept, &mut self.rays, &self.library, &mut self.textures, part, self.waits)
        })?;
        self.clusters = kept.clusters;
        self.drawn.clone_from(&kept.owners);
        self.make_lists(c.gpu, kept.clusters)?;
        self.textures.consume_feedback(c.gpu);
        self.textures.load(c, self.waits)?;
        let sheets = self.sheets_on_card(c, scene)?;
        let sheets = if sheets.is_empty() { 0 } else { c.data(&sheets)? };
        // Those that were asked for just now may be there.
        kept.refresh(self, scene);
        self.soft.refresh_materials(kept, &self.library, &mut self.textures, self.waits);
        if has_ground {
            kept.look(&self.looks(scene, ground_kind));
        }
        let (feedback, feedback_cols, feedback_rows) =
            self.textures.prepare_feedback(c, targets.size[0], targets.size[1])?;
        let min_lods = c.data(self.textures.min_lods())?;
        let current_mips = c.data(self.textures.current_mips())?;
        let tex_table_len = self.textures.min_lods().len().min(self.textures.current_mips().len()) as u32;
        self.troubles.append(&mut self.textures.troubles);
        c.zone("bend", |c| self.bends.run(c, &self.book))?;
        let lists = self.lists.as_ref().ok_or("no lists")?;
        let crate::scene::Sun { way: sun, color: sun_color, above: sun_above, size: sun_size, day: day_sun, night } = scene.sun(part);
        let (squares, is_due) = {
            let turn = (targets.frames > 0).then_some(targets.frames);
            {
                let (side, is_simple) = (self.side(targets), self.is_simple());
                self.sun_squares.next(eye, sun, scene.seconds, side, turn, is_simple)
            }
        };
        let hides = eye.camera.flat == 0.0;
        // Shadows of weak cards get coarser triangles.
        let finer = if self.is_simple() { 0.45 } else { 1.0 };
        let mut views = vec![view(matrix, steady_before, eye.place.position, hides, eye.detail(size))];
        views.extend(squares.iter().map(|s| view(s.0, s.0, eye.place.position, false, finer / s.2)));
        let mut lights = scene.lights(part);
        lights.extend(self.library.air(|air| air.flashes(scene.seconds + (part as f64 - 1.0) * scene.dt as f64)));
        let lists_at = kept.upload(c)?;
        let rays = c.zone("ray structures", |c| {
            let lively = self.rays.build(c)?;
            kept.build_rays(c, &lively, eye.place.position)
        })?;
        targets.probes.prepare(c);
        let cells = self.cells.fill(&lights.iter().map(|l| (l.position, l.reach)).collect::<Vec<_>>(), eye.place.position);
        let (starts, list) = (c.data(&self.cells.starts)?, c.data(&self.cells.list)?);
        let cells = c.data(&[crate::cells::Table { head: cells, starts, list }])?;
        let (maps, library) = (&mut self.maps, &self.library);
        let mut wrong = Vec::new();
        let mut image = |c: &mut Commands, name: &str| {
            maps.image(c, library, name).map(|i| (i.texture, i.size[0].max(i.size[1]))).map_err(|why| wrong.push(why)).ok()
        };
        let films = self.library.with_dust(<[_]>::to_vec);
        let marks = self.marks.fill(c, scene, &films, eye.place.position, part, &mut image, &mut self.troubles)?;
        self.troubles.append(&mut wrong);
        let (this, last) = (targets.frames as usize % 2, 1 - targets.frames as usize % 2);
        let lamps = if rays != 0 { targets.lamps_calm[targets.frames as usize % 2].map(|i| i.texture) } else { [0; 2] };

        let air = self.airs.step(c, &self.book, &self.library, scene, part, (self.waits, self.spares))?;
        let water = self.waters.step(c, &self.book, &self.library, scene, part)?;
        let has_glass = kept.has_glass;
        let (fog_color, fog, fog_thins) = fog(&scene.sky);
        // Flat pictures look along their fog, not through it.
        let has_fog = fog > 0.0 && eye.camera.flat <= 0.0;
        let [history, next] = if targets.frames % 2 == 0 { targets.steady } else { [targets.steady[1], targets.steady[0]] };
        let now = scene.seconds + (part as f64 - 1.0) * scene.dt as f64;
        let has_splashes = self.effects.has_splashes(now, &self.library);
        let sky = Weather::sky(&scene.sky);
        let weather = self.weather.data(c, &sky, eye.place.position, now, rays != 0)?;
        let falls = sky.rain.max(sky.snow) > 0.0 && eye.camera.flat <= 0.0;
        let look = &scene.look;
        let blurs = !self.spares && self.chosen.is_none_or(|k| k.blurs) && look.motion_blur > 0.0 && targets.frames > 0;
        let is_focused = eye.camera.focus > 0.0 && eye.camera.soft > 0.0 && eye.camera.flat <= 0.0;
        // A part is looked at as it is, without air, water and light things in front of it.
        let is_alone = self.part > crate::told::BRIGHT;
        let (blurs, is_focused, falls) = (blurs && !is_alone, is_focused && !is_alone, falls && !is_alone);
        let is_topped = if is_alone { !self.tags.is_empty() } else { blurs || is_focused || falls || !(scene.sprites.is_empty() && scene.words.is_empty() && self.tags.is_empty() && scene.effects.is_empty() && !self.has_effects && !has_splashes && self.library.trails(|t| t.is_empty())) };
        self.has_effects = !scene.effects.is_empty() || has_splashes;
        let shown = if is_topped { targets.topped.texture } else { next.texture };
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
            clouds: sky.clouds,
            number: targets.frames,
            light_count: lights.len() as u32,
            chunk_count: lists_at.chunk_count,
            flags: if targets.frames == 0 { FIRST_FRAME } else { 0 } | if kept.has_rich { RICH } else { 0 } | if kept.has_glass { GLASS } else { 0 } | if self.spares { SPARE } else { 0 } | if self.is_fresh { FRESH } else { 0 },
            most_clusters: lists.room,
            cascades: squares.map(|s| Vec4::new(s.1, s.2, s.1 / s.2 / SHADOW_SIZE as f32, 0.0)),
            meshes: lists_at.meshes,
            instances: lists_at.instances,
            materials: lists_at.materials,
            lights: c.data(&lights)?,
            chunks: lists_at.chunks,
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
                sky: self.skies.seen(),
                shadows: self.shadows.texture,
                bloom: targets.bloom.texture,
                dark: targets.dark.texture,
                glow: targets.glow.texture,
                resolved: shown,
                cover: targets.covers[this].texture,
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
            known: targets.probes.known.address,
            asks: targets.probes.asks.address,
            most_asks: targets.probes.most_asks,
            dice: self.dice.texture,
            size_before: Vec2::new(targets.size_before[0] as f32, targets.size_before[1] as f32),
            traced: TracedImages { lamps: lamps[0], lamps_whole: lamps[1], fog: if has_fog { targets.fog[2].texture } else { 0 }, gathered: if rays != 0 { targets.gathered[4][0].texture } else { 0 }, mirror: if rays != 0 { targets.mirror[1 + this].texture } else { 0 }, gathered_lean: targets.gathered[4][1].texture, sun_seen: if rays != 0 { targets.sun_seen[1 + this].texture } else { 0 }, cloud_shade: self.skies.shade(&sky) },
            airs: air.list,
            air_count: air.count,
            fog_thins,
            feedback,
            min_lods,
            current_mips,
            feedback_cols,
            feedback_rows,
            tex_table_len,
            own: scene.own.filter(|_| neck.is_some()).map_or(0, |e| e.index + 1),
            sun_above,
            water_count: water.count,
            day_sun,
            night,
            waters: water.list,
            weather,
            wind: scene.sky.wind,
            leaf_time: now as f32,
            leaf_time_before: kept.leaf_time.replace(now as f32).unwrap_or(now as f32),
            neck: neck.map_or(Vec4::ZERO, |n| n.0),
            part: self.part,
            land_ends: if has_ground { reach } else { 0.0 },
            asked: self.asked.map_or([-1; 2], |a| a.0),
            told: self.asked.map_or(0, |a| a.1),
            high: Vec4::new(sky.high, sky.high_torn, aero_math::cos(sky.high_way.to_radians()), aero_math::sin(sky.high_way.to_radians())),
            sheets,
            high_drift: Vec2::new(sky.wind.x, sky.wind.z) * (now as f32 * 0.003) + Vec2::new(17.3, -9.1) * (sky.seed % 1000) as f32,
        };
        let frame = c.data(&[frame])?;
        self.frame = frame;

        self.cull_and_draw(c, targets, frame, lists_at.chunk_count, (rays == 0).then_some(is_due))?;
        let get = |name: &str| self.book.get(name);
        c.barrier(Commands::RASTER, Commands::COMPUTE);
        let (from, to) = COMPUTE_TO_COMPUTE;
        let (small, full) = (groups(targets.size), groups(targets.output_size));
        let is_simple = self.is_simple();
        // One lane for each pixel that has rays.
        let raying = |[w, h]: [u32; 2]| groups([if self.spares { w.div_ceil(2) } else { w }, h]);

        let (surface, half) = (get("render/surface.comp")?, get("render/half.comp")?);
        c.zone("surface", |c| {
            let push = To {
                frame,
                to: [targets.color.storage, targets.normal.storage, targets.motion.storage, targets.glow.storage],
            };
            c.dispatch(&surface, &push, small);
        });
        if let Some((cells, marks)) = marks {
            let put = get("render/marks.comp")?;
            c.barrier(from, to);
            let push = MarksPush { frame, cells, marks, to: [targets.color.storage, targets.normal.storage, targets.glow.storage] };
            c.zone("marks", |c| c.dispatch(&put, &push, small));
        }
        self.plants.start(now as f32);
        let times = self.plants.times();
        let has_grass = library.plants(|plan| {
            self.plants.grass.prepare(c, frame, plan, eye.place.position, matrix, scene.sky.wind, times, targets.size[1])
        })?;
        if has_grass {
            let grass = get("grass")?;
            c.barrier(from, Commands::RASTER);
            let colors = [
                Target::keep(&targets.color),
                Target::keep(&targets.normal),
                Target::keep(&targets.motion),
                Target::keep(&targets.glow),
            ];
            let area = Some([0, 0, targets.size[0], targets.size[1]]);
            c.zone("grass", |c| {
                c.begin(&Pass { colors: &colors, depth: Some(Target::keep(&targets.depth)), area, ..Default::default() });
                let plan = &self.plants.grass;
                if self.has_mesh_shader {
                    c.draw_mesh(&grass, &plan.push, [plan.groups, 1, 1]);
                } else {
                    c.draw(&grass, &plan.push, 288, plan.groups);
                }
                c.end();
            });
            c.barrier(Commands::RASTER, Commands::COMPUTE);
        }
        let imp_count = if let Some(imp) = &self.impostor_atlas {
            let (ic, in_) = self.plants.ensure_impostor_images(c, imp)?;
            library.plants(|plan| {
                self.plants.prepare_impostors(c, frame, plan, &imp.frames, ic, in_, scene.sky.wind)
            })?
        } else { 0 };
        if imp_count > 0 {
            let imp_cull = get("render/plant_impostor_cull.comp")?;
            let imp_draw = get("impostors")?;
            c.zone("impostors", |c| {
                c.dispatch(&imp_cull, &self.plants.imp_cull_push, [imp_count.div_ceil(64), 1, 1]);
                c.barrier(Commands::COMPUTE, Commands::INDIRECT | Commands::RASTER);
                let colors = [
                    Target::keep(&targets.color),
                    Target::keep(&targets.normal),
                    Target::keep(&targets.motion),
                    Target::keep(&targets.glow),
                ];
                let area = Some([0, 0, targets.size[0], targets.size[1]]);
                c.begin(&Pass { colors: &colors, depth: Some(Target::keep(&targets.depth)), area, ..Default::default() });
                if let Some(args) = &self.plants.args_buf {
                    if self.has_mesh_shader {
                        c.draw_mesh_indirect(&imp_draw, &self.plants.imp_draw_push, args, 0);
                    } else {
                        c.draw_indirect(&imp_draw, &self.plants.imp_draw_push, args, 16, 1);
                    }
                }
                c.end();
            });
            c.barrier(Commands::RASTER, Commands::COMPUTE);
        }
        if weather != 0 {
            let lies = get("render/weather.comp")?;
            c.barrier(from, to);
            c.zone("weather", |c| -> Result<()> {
                self.weather.look_down(c, &self.book, frame)?;
                c.barrier(from, to);
                c.dispatch(&lies, &To { frame, to: [targets.color.storage, targets.normal.storage, targets.glow.storage, 0] }, small);
                Ok(())
            })?;
        }
        if targets.frames == 0 && self.waits {
            self.skies.seek();
        }
        c.zone("sky", |c| self.skies.step(c, &self.book, frame, &sky, (sun, sun_above), eye.place.position, now, is_simple && !self.waits))?;
        c.barrier(from, to);
        if rays == 0 {
            let dark = get("render/dark.comp")?;
            let has_none = self.chosen.is_some_and(|k| !k.has_corners) as u32;
            // Half the size does for the simple one.
            let size = if is_simple { groups(targets.size.map(|n| n.div_ceil(2))) } else { small };
            c.zone("dark", |c| c.dispatch(&dark, &To { frame, to: [targets.dark.storage, has_none] }, size));
        }
        if lamps[0] != 0 {
            let trace = get("render/lamps.comp")?;
            let calm = get("render/lamps_calm.comp")?;
            let raw = [targets.lamps[0], targets.lamps[1], targets.sun_seen[0]];
            c.zone("direct", |c| c.dispatch(&trace, &To { frame, to: raw.map(|i| i.storage) }, raying(targets.size)));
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
            let half = targets.size.map(|n| n.div_ceil(2));
            let (asked, join) = (get("render/asked.comp")?, get("render/probe_join.comp")?);
            let is_slow = !c.gpu.is_fast && !self.waits;
            let probes = &targets.probes;
            c.zone("probes", |c| {
                probes.choose(c, &pick, frame, self.spares, is_slow, self.book.ordered_probes);
                c.dispatch_indirect(&trace, &probes.push(frame), &probes.picked, 0);
            });
            c.zone("gather", |c| c.dispatch(&gather, &To { frame, to: [a.storage, b.storage] }, raying(half)));
            c.barrier(from, to | Commands::INDIRECT);
            c.zone("asked", |c| c.dispatch_indirect(&asked, &AskedPush { frame, probes: probes.came.address, to: [a.storage, b.storage] }, &probes.asks, 0));
            c.barrier(from, to);
            c.zone("probes join", |c| c.dispatch_indirect(&join, &probes.push(frame), &probes.picked, 0));
            let half = groups(half);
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
            let (mirror_pick, mirror, calm) = (get("render/mirror_pick.comp")?, get("render/mirror.comp")?, get("render/mirror_calm.comp")?);
            c.zone("mirror", |c| {
                let push = |pass| MirrorPush { frame, picked: targets.picked.address, to: targets.mirror[0].storage, pass };
                c.dispatch(&mirror_pick, &push(0), [1, 1, 1]);
                c.barrier(from, to);
                c.dispatch(&mirror_pick, &push(1), small);
                c.barrier(Commands::COMPUTE, Commands::COMPUTE | Commands::INDIRECT);
                c.dispatch_indirect(&mirror, &push(2), &targets.picked, 0);
            });
            c.barrier(from, to);
            c.zone("mirror calm", |c| {
                let [raw, old, new] = [targets.mirror[0].texture, targets.mirror[1 + last].texture, targets.mirror[1 + this].storage];
                c.dispatch(&calm, &To { frame, to: [raw, old, targets.lamps_calm[last][0].texture, new] }, small);
            });
        }
        c.barrier(from, to);
        if air.count > 0 {
            self.airs.light(c, &self.book, frame, air)?;
            c.barrier(from, to);
        }
        if has_fog {
            let (cells, sum) = (get("render/fog.comp")?, get("render/fog_sum.comp")?);
            let [new, old, whole] = [targets.fog[this], targets.fog[last], targets.fog[2]];
            let size = [new.desc.width, new.desc.height, new.desc.depth];
            c.zone("fog", |c| {
                let knows = targets.frames > 0 && targets.fog_known;
                c.dispatch(&cells, &FogPush { frame, to: new.storage, from: old.texture, size, has_before: knows as u32 }, size.map(|n| n.div_ceil(4)));
                c.barrier(from, to);
                c.dispatch(&sum, &FogPush { frame, to: whole.storage, from: new.texture, size, has_before: 0 }, groups([size[0], size[1]]));
                c.barrier(from, to);
            });
        }
        targets.fog_known = has_fog;
        let light = get("render/light.comp")?;
        // Water mirrors, and lets light through. For all else a part shows what is under it.
        let has_water = water.count > 0 && (!is_alone || matches!(self.part, crate::told::THROUGH | crate::told::MIRROR));
        let lit_to = if has_water { targets.mirror[0].storage } else { targets.light.storage };
        c.zone("light", |c| c.dispatch(&light, &To { frame, to: [lit_to, 0] }, small));
        c.barrier(from, to);
        if (look.bands > 0.0 || look.line > 0.0) && !is_alone {
            let drawn = get("render/drawn.comp")?;
            let ink = {
                let c = look.line_color;
                Vec3::new(light_of(c.x), light_of(c.y), light_of(c.z))
            };
            c.zone("drawn", |c| c.dispatch(&drawn, &DrawnPush { frame, to: lit_to, bands: look.bands, line: look.line, ink }, small));
            c.barrier(from, to);
        }
        if has_glass && !is_alone {
            let (glass, calm) = (get("render/glass.comp")?, get("render/glass_calm.comp")?);
            c.zone("glass", |c| {
                // Nobody needs the lamps' raw light any more.
                let raw = &targets.lamps[0];
                c.dispatch(&glass, &To { frame, to: [raw.storage, 0] }, small);
                c.barrier(from, to);
                c.dispatch(&calm, &To { frame, to: [raw.texture, lit_to] }, small);
            });
            c.barrier(from, to);
        }
        if has_water {
            // Nobody needs what things shine any more.
            let spray = if water.drop_count > 0 && !is_alone { targets.glow.texture } else { 0 };
            if spray != 0 {
                let draws = get("flying water")?;
                c.barrier(Commands::COMPUTE, Commands::RASTER);
                c.zone("flying water", |c| {
                    c.begin(&Pass { colors: &[Target::clear(&targets.glow, [0.0; 4])], area: Some([0, 0, targets.size[0].div_ceil(crate::water::COARSE), targets.size[1].div_ceil(crate::water::COARSE)]), ..Default::default() });
                    let push = crate::water::SprayPush { frame, drops: water.drops, late: (part - 1.0) * scene.dt };
                    c.draw(&draws, &push, 6, water.drop_count * crate::water::PARTS);
                    c.end();
                });
                c.barrier(Commands::RASTER, Commands::COMPUTE);
            }
            let shade = get("render/water.comp")?;
            let push = crate::water::WaterPush {
                frame,
                waters: water.list,
                count: water.count,
                behind: targets.mirror[0].texture,
                to: targets.light.storage,
                motion: targets.motion.storage,
                spray,
                seconds,
            };
            c.zone("water", |c| c.dispatch(&shade, &push, small));
            c.barrier(from, to);
        }
        if air.count > 0 && !is_alone {
            let (seen, over) = (get("render/air_seen.comp")?, get("render/air_over.comp")?);
            c.zone("air seen", |c| {
                let half = groups(targets.size.map(|n| n.div_ceil(2)));
                c.dispatch(&seen, &[frame, air.list, air.count as u64 | (targets.air.storage as u64) << 32, air.noise as u64], half);
                c.barrier(from, to);
                c.dispatch(&over, &To { frame, to: [targets.air.texture, targets.light.storage] }, small);
                c.barrier(from, to);
            });
        }
        let join = get("render/steady.comp")?;
        let also = if is_topped { targets.topped.storage } else { 0 };
        let cover_before = if targets.covers_known { targets.covers[1 - this].texture } else { 0 };
        c.zone("steady", |c| c.dispatch(&join, &To { frame, to: [next.storage, also, targets.topped_depth.storage, targets.covers[this].storage, cover_before] }, full));
        targets.covers_known = is_topped;
        c.barrier(from, to);
        if blurs {
            // Pictures may come faster or slower than 60 times a second, but the shutter stays open for the same time.
            let longer = look.motion_blur * (1.0 / 60.0 / seconds.max(1e-4)).clamp(0.1, 4.0);
            let (moved, blur) = (get("render/moved.comp")?, get("render/blur.comp")?);
            let [first, second] = &targets.moved;
            c.zone("motion blur", |c| {
                let squares = groups([first.desc.width, first.desc.height]);
                c.dispatch(&moved, &LensPush { frame, to: [0, first.storage], number: [longer, 0.0] }, squares);
                c.barrier(from, to);
                c.dispatch(&moved, &LensPush { frame, to: [first.texture, second.storage], number: [longer, 0.0] }, squares);
                c.barrier(from, to);
                let to = [second.texture, next.texture, targets.topped_depth.texture, targets.topped.storage];
                c.dispatch(&blur, &LensPush { frame, to, number: [longer, 0.0] }, full);
            });
            c.barrier(from, to);
        }
        if is_focused {
            // 60 mm of glass in front of 85 mm, on film that is 24 mm high, sees 16 degrees. For the wider views of games
            // a third of that looks as soft: the radius of a point's disc.
            let wide = 0.07 * eye.camera.soft;
            let (unsharp, focus) = (get("render/unsharp.comp")?, get("render/focus.comp")?);
            let [first, half] = targets.unsharp(c.gpu)?;
            let (seen, depth) = (targets.topped, targets.topped_depth.texture);
            c.zone("focus", |c| {
                let number = [eye.camera.focus, wide];
                let size = groups([half.desc.width, half.desc.height]);
                c.dispatch(&unsharp, &LensPush { frame, to: [seen.texture, depth, first.storage], number }, size);
                c.barrier(from, to);
                c.dispatch(&unsharp, &LensPush { frame, to: [first.texture, 0, half.storage], number }, size);
                c.barrier(from, to);
                c.dispatch(&focus, &FocusPush { frame, to: [seen.texture, depth, seen.storage], number, unsharp: half.texture }, full);
            });
            c.barrier(from, to);
        }
        if falls {
            let fall = get("render/fall.comp")?;
            c.zone("rain and snow", |c| c.dispatch(&fall, &To { frame, to: [targets.topped.storage, 0] }, full));
            c.barrier(from, to);
        }
        if is_topped {
            let sun_seen = if rays != 0 && lamps[0] != 0 { targets.sun_seen[1 + this].texture } else { 0 };
            self.draw_flat(c, &targets.top(), scene, eye, part, steady, (self.skies.seen(), sun_seen))?;
        }

        let get = |name: &str| self.book.get(name);
        let (bloom, bloom_size) = (get("render/bloom.comp")?, targets.bloom.size());
        c.zone("bloom", |c| {
            // The simple one has no largest level.
            let first = is_simple as u32;
            let size = level_size(bloom_size, first);
            let push = Level { from: shown, level: 0, to: targets.bloom.storage + first, size, wraps: 0, limit: 6e4, grey: 0.0 };
            c.dispatch(&half, &push, groups(size));
            for level in first + 1..targets.bloom.desc.mips {
                c.barrier(from, to);
                smaller_one(c, &half, &targets.bloom, level, false, 6e4, (0, 0.0));
            }
            for level in (first..targets.bloom.desc.mips - 1).rev() {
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
            let push = FinishPush { frame, meter: targets.meter.address, to: targets.output.storage, seconds, rows: look.pixels, colors: look.colors, sparkle: look.sparkle, flare: look.flare, even: look.even, metered: eye.camera.metered, adapt: eye.camera.adapt };
            // The light of one part says nothing about how bright the whole picture is.
            if !is_alone {
                c.dispatch(&meter, &push, [1, 1, 1]);
            }
            c.barrier(Commands::COMPUTE, Commands::COMPUTE);
            c.dispatch(&finish, &push, full);
        });
        // The words of the last whole picture aren't of this one.
        if !is_alone || is_topped {
            self.draw_screen(c, targets)?;
        }
        if let Some(overlay) = self.overlay.as_mut().filter(|_| self.part == 0) {
            overlay.draw(c, &self.book, targets)?;
        }
        c.barrier(Commands::ALL, Commands::ALL);
        targets.frames += 1;
        targets.last_eye = Some(*eye);
        targets.before = steady;
        targets.size_before = targets.size;
        Ok(())
    }

    /// Queues physics impact dust puffs for the next rendered frame.
    pub fn queue_impact_dust(&mut self, items: &[crate::effects::ImpactDust]) {
        match self.plain.as_mut().filter(|_| self.paints) {
            Some(plain) => plain.air.queue_impacts(items),
            None => self.effects.queue_impacts(items),
        }
    }

    /// What flies off where two things hit each other. The materials are numbered as in `aero_game::STUFF`.
    pub fn hit(&mut self, at: Vec3, normal: Vec3, impulse: f32, of: u8, on: u8) {
        match self.plain.as_mut().filter(|_| self.paints) {
            Some(plain) => plain.air.hit(at, normal, impulse, of, on),
            None => self.effects.hit(at, normal, impulse, of, on),
        }
    }

    /// Sprites, words and particles on top of the joined frames.
    pub(crate) fn draw_flat(&mut self, c: &mut Commands, onto: &Onto, scene: &Scene, eye: &Eye, part: f32, matrix: aero_math::Mat4, (sky, sun_seen): (u32, u32)) -> Result<()> {
        self.effects.set_spare(self.spares);
        let (mut effects, view) = c.zone("effects", |c| self.effects.step(c, onto, scene, eye, matrix, sky, sun_seen, part, &self.airs, &self.library))?;
        let mut knots: Vec<Knot> = Vec::new();
        let trails = self.library.trails(|t| t.collect(scene, eye, part, &mut knots));
        let knots = c.data(&knots)?;
        effects.extend(trails.iter().zip(TRAILS..).map(|(t, n)| (t.far, n)));
        let flames = crate::flames::collect(scene, eye, part);
        effects.extend(flames.iter().zip(FLAMES..).map(|(t, n)| (t.far, n)));
        let noise = if flames.is_empty() { 0 } else { self.skies.noise(c, &self.book)? };
        let size = Vec2::new(onto.size[0] as f32, onto.size[1] as f32);
        let area = Some([0, 0, onto.size[0], onto.size[1]]);
        self.gather(c, scene, eye, part, &effects, size)?;
        if self.flats.runs.is_empty() {
            return Ok(());
        }
        let has_world_flats = self.flats.runs.iter().any(|r| matches!(r, Run::Flats(..)));
        let has_effects = !effects.is_empty();
        if has_effects && !has_world_flats && trails.is_empty() && flames.is_empty() {
            c.barrier(Commands::COMPUTE, Commands::RASTER);
            c.zone("effects half", |c| self.effects.draw_half(c, onto, &view))?;
            c.barrier(Commands::RASTER, Commands::COMPUTE);
            return Ok(());
        }
        let (pipeline, bands) = (self.book.get("flat in the world")?, self.book.get("trails")?);
        let fires = self.book.get("flames")?;
        let mut slice_batch: Vec<u32> = Vec::with_capacity(32);
        c.zone("flat", |c| {
            c.barrier(Commands::COMPUTE, Commands::RASTER);
            for run in &self.flats.runs {
                match *run {
                    Run::Effect(index) if index < TRAILS => slice_batch.push(index),
                    other => {
                        if !slice_batch.is_empty() {
                            self.effects.draw_slices_half(c, onto, &slice_batch, &view)?;
                            slice_batch.clear();
                            c.barrier(Commands::RASTER, Commands::RASTER);
                        }
                        c.begin(&Pass { colors: &[Target::keep(&onto.image)], area, ..Default::default() });
                        match other {
                            Run::Flats(first, count) => {
                                let list = self.flat_list + first as u64 * std::mem::size_of::<Flat>() as u64;
                                c.draw(&pipeline, &[self.frame, list], 6, count);
                            }
                            Run::Effect(index) if index >= FLAMES => {
                                let push = FlamePush { frame: self.frame, noise, ..flames[(index - FLAMES) as usize].push };
                                c.draw(&fires, &push, 6, 1);
                            }
                            Run::Effect(index) => {
                                let t = &trails[(index - TRAILS) as usize];
                                let first = knots + t.first as u64 * std::mem::size_of::<Knot>() as u64;
                                c.draw(&bands, &TrailPush { frame: self.frame, knots: first, color: t.color, count: t.count, tail: t.tail }, t.corners(), 1);
                            }
                        }
                        c.end();
                        c.barrier(Commands::RASTER, Commands::RASTER);
                    }
                }
            }
            if !slice_batch.is_empty() {
                self.effects.draw_slices_half(c, onto, &slice_batch, &view)?;
            }
            c.barrier(Commands::RASTER, Commands::COMPUTE);
            Ok(())
        })
    }

    /// Sprites and words on the finished picture. Each has a short shader of its own, because a processor that draws
    /// works through all branches of a shader for every pixel.
    pub(crate) fn draw_screen(&mut self, c: &mut Commands, targets: &Targets) -> Result<()> {
        let mut first = self.flats.screen as usize;
        if first == self.flats.all.len() {
            return Ok(());
        }
        let [pictures, words] = [self.book.get("pictures on the screen")?, self.book.get("words on the screen")?];
        c.barrier(Commands::COMPUTE, Commands::RASTER);
        c.begin(&Pass { colors: &[Target::keep(&targets.output)], ..Default::default() });
        for run in self.flats.all[first..].chunk_by(|a, b| a.how & LETTER == b.how & LETTER) {
            let list = self.flat_list + (first * std::mem::size_of::<Flat>()) as u64;
            let how = if run[0].how & LETTER != 0 { &words } else { &pictures };
            c.draw(how, &[self.frame, list], 6, run.len() as u32);
            first += run.len();
        }
        c.end();
        Ok(())
    }

    /// Whole clusters and those with holes, as `cull.comp` has listed them.
    fn draw_list(&self, c: &mut Commands, [whole, holed]: [&Pipeline; 2], push: &DrawPush, list: &Buffer) {
        if self.has_mesh_shader {
            c.draw_mesh_indirect(whole, push, list, 0);
            c.draw_mesh_indirect(holed, push, list, 16);
        } else {
            c.draw_indirect(whole, push, list, 32, 1);
            c.draw_indirect(holed, push, list, 48, 1);
        }
    }

    fn cull_and_draw(&self, c: &mut Commands, targets: &Targets, frame: u64, chunks: u32, shadows: Option<[bool; CASCADES]>) -> Result<()> {
        let lists = self.lists.as_ref().ok_or("no lists")?;
        let cull = self.book.get("render/cull.comp")?;
        let is_due = shadows;
        let (clusters, shadows) = (self.book.get("clusters")?, self.book.get("shadows")?);
        let (holed_clusters, holed_shadows) = (self.book.get("clusters with holes")?, self.book.get("shadows with holes")?);
        let pyramid = self.book.get("render/pyramid.comp")?;
        // Rows of 256 groups for drawing, and one row for the second look.
        // The same for cards without mesh shaders: instances of 124 triangles.
        let empty = c.room(64)?;
        empty.write(0, &[256u32, 0, 1, 0, 256, 0, 1, 0, 372, 0, 0, 0, 372, 0, 0, 0]);
        for list in &lists.drawn {
            c.copy(&empty, list, 0);
        }
        let none = c.room(16)?;
        none.write(0, &[0u32, 1, 1, 0]);
        c.copy(&none, &lists.later, 0);
        for large in &lists.large {
            c.copy(&none, large, 0);
        }
        c.barrier(Commands::COPY, Commands::COMPUTE);
        let push = |list: usize, view: usize, pass: u32| CullPush {
            frame,
            list: lists.drawn[list].address,
            later: lists.later.address,
            large: lists.large[view].address,
            view: view as u32,
            pass,
        };
        let ready = Commands::INDIRECT | Commands::RASTER | Commands::COMPUTE;
        c.zone("cull", |c| {
            let has_shadows = self.chosen.is_none_or(|k| k.shadows > 0);
            let is_wanted = |view: usize| view == 0 || has_shadows && is_due.is_some_and(|due| due[view - 1]);
            let all = [(0, 0), (2, 1), (3, 2), (4, 3), (5, 4)];
            for (list, view) in all.into_iter().filter(|a| is_wanted(a.1)) {
                c.dispatch(&cull, &push(list, view, 0), [chunks.div_ceil(64).max(1), 1, 1]);
            }
            c.barrier(Commands::COMPUTE, Commands::COMPUTE | Commands::INDIRECT);
            for (list, view) in all.into_iter().filter(|a| is_wanted(a.1)) {
                c.dispatch_indirect(&cull, &push(list, view, 2), &lists.large[view], 0);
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
            self.draw_list(c, [&clusters, &holed_clusters], &push, &lists.drawn[list]);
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
        // Without it, a bit less is hidden: what the second look has found.
        if !self.is_simple() {
            c.zone("pyramid", |c| depth_levels(c, &pyramid, targets));
        }
        let Some(is_due) = is_due else { return Ok(()) };
        c.zone("shadows", |c| {
            if self.shadows.desc.width == 1 || self.chosen.is_some_and(|k| k.shadows == 0) {
                c.begin(&Pass { depth: Some(Target::clear(&self.shadows, [0.0; 4])), ..Default::default() });
                c.end();
                return;
            }
            let side = self.side(targets);
            for i in (0..CASCADES).filter(|i| is_due[*i]) {
                let area = Some([(i as u32 & 1) * SHADOW_SIZE, (i as u32 >> 1) * SHADOW_SIZE, side, side]);
                let depth = Some(Target::clear(&self.shadows, [0.0; 4]));
                c.begin(&Pass { depth, area, bias: [-1.0, -1.5], ..Default::default() });
                let push = DrawPush { frame, list: lists.drawn[2 + i].address, view: 1 + i as u32, pad: 0 };
                self.draw_list(c, [&shadows, &holed_shadows], &push, &lists.drawn[2 + i]);
                c.end();
            }
        });
        Ok(())
    }

    pub(crate) fn count_pixels(&self, c: &mut Commands, targets: &Targets, from: &Buffer, list: &Buffer, count: u32) -> Result<()> {
        let to = from.address + 16;
        let seen = self.book.get("render/seen.comp")?;
        c.dispatch(&seen, &To { frame: self.frame, to: [to as u32, (to >> 32) as u32] }, groups(level_size(targets.size, 1)));
        if !self.flats.patches.is_empty() {
            let first = self.drawn.len() as u32;
            let numbered = |(i, p): (usize, &(Entity, Patch))| {
                let mut patch = p.1;
                patch.number = first + i as u32;
                patch
            };
            let list: Vec<Patch> = self.flats.patches.iter().enumerate().map(numbered).collect();
            let push = [self.frame, to, c.data(&list)?, list.len() as u64];
            c.dispatch(&self.book.get("render/seen_flat.comp")?, &push, [(list.len() as u32).div_ceil(64), 1, 1]);
        }
        c.barrier(Commands::COMPUTE, Commands::COMPUTE);
        c.dispatch(&self.book.get("render/seen_list.comp")?, &[from.address, list.address, count as u64], [count.div_ceil(64), 1, 1]);
        Ok(())
    }
}

/// Fills the smaller levels of an image from its first.
pub(crate) fn smaller(c: &mut Commands, half: &Pipeline, image: &Image, wraps: bool, limit: f32, grey: (u32, f32)) {
    for level in 1..image.desc.mips {
        c.barrier(Commands::COMPUTE, Commands::COMPUTE);
        smaller_one(c, half, image, level, wraps, limit, grey);
    }
}

pub(crate) fn smaller_one(c: &mut Commands, half: &Pipeline, image: &Image, level: u32, wraps: bool, limit: f32, grey: (u32, f32)) {
    let size = level_size(image.size(), level);
    let push = Level { from: image.texture, level: level - 1, to: image.storage + level, size, wraps: wraps as u32, limit, grey: if level == grey.0 { grey.1 } else { 0.0 } };
    c.dispatch(half, &push, groups(size));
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
