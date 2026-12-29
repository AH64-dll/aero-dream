//! Copies of meshes that bones and weights have bent, one for each thing that is seen. The GPU makes them.
use crate::book::Book;
use crate::camera::Sight;
use crate::data::MeshData;
use crate::mesh::{Mesh, Stock};
use crate::pose::Pose;
use crate::Result;
use aero_assets::CookedMorphDelta;
use aero_gpu::{Buffer, Commands, Gpu, Memory};
use aero_math::{Mat4, Vec3, Vec4};
use aero_world::Entity;
use std::collections::BTreeMap;

struct Bent {
    generation: u32,
    version: u32,
    buffer: Buffer,
    vertices: u64,
    /// Which half has the newest vertices.
    half: u64,
    /// How many of the vertices each half has.
    bent: [u32; 2],
    /// Which palette they follow from.
    pose: u64,
    weights: Vec<f32>,
    /// Which palette the copy for rays follows from, and whether it has one of its own.
    hit_pose: Option<u64>,
    is_seen: bool,
}

/// The bones of one thing, which all of its parts share.
struct Palette {
    bones: Vec<Mat4>,
    /// Another one for each change.
    number: u64,
    address: u64,
    is_seen: bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BendPush {
    from: u64,
    joints: u64,
    weights: u64,
    bones: u64,
    offsets: u64,
    to: u64,
    count: u32,
    bone_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SpherePush {
    clusters: u64,
    corners: u64,
    vertices: u64,
    to: u64,
    count: u32,
    finest: f32,
}

#[derive(Default)]
pub(crate) struct Bends {
    /// Someone waits for a picture that is right in everything.
    pub is_exact: bool,
    /// The graphics chip has little time.
    pub hurries: bool,
    /// Another one for each picture.
    turn: u32,
    list: BTreeMap<(u32, u32), Bent>,
    jobs: Vec<(BendPush, Option<SpherePush>)>,
    /// By the index of the entity and the number of the skin.
    palettes: BTreeMap<(u32, u32), Palette>,
    palette: Vec<Mat4>,
    changes: u64,
    offsets: Vec<[Vec3; 2]>,
}

impl Bends {
    /// The bones of this skin as they are now: their number and address, and how many there are.
    fn palette(&mut self, c: &mut Commands, stock: &Stock, mesh: &Mesh, entity: Entity, pose: &Pose) -> Result<(u64, u64, u32)> {
        let key = (entity.index, mesh.part.skin_index);
        if let Some(p) = self.palettes.get(&key).filter(|p| p.is_seen) {
            return Ok((p.number, p.address, p.bones.len() as u32));
        }
        if !stock.model.rig.palette(&stock.model.cooked, &mesh.part, pose, &mut self.palette) {
            self.palette.clear();
        }
        let address = if self.palette.is_empty() { 0 } else { c.data(&self.palette)? };
        let old = self.palettes.entry(key).or_insert_with(|| Palette { bones: Vec::new(), number: 0, address, is_seen: true });
        if old.number == 0 || old.bones != self.palette {
            self.changes += 1;
            old.number = self.changes;
            old.bones.clone_from(&self.palette);
        }
        (old.address, old.is_seen) = (address, true);
        Ok((old.number, address, old.bones.len() as u32))
    }

    /// Every how many pictures rays get to know how somebody stands who is this far away. What is in the picture itself is always
    /// as it is now: only shadows and mirrors of those far away are a moment late.
    fn patience(&self, far: f32) -> u32 {
        match (self.hurries, far) {
            _ if self.is_exact => 1,
            (true, f) if f > 24.0 => 6,
            (true, f) if f > 9.0 => 3,
            (false, f) if f > 40.0 => 3,
            _ => 1,
        }
    }

    /// The mesh as this thing has it now, and whether that is new for rays. `matrix` puts it into the world.
    #[allow(clippy::too_many_arguments)]
    pub fn add(&mut self, c: &mut Commands, stock: &Stock, number: u32, entity: Entity, pose: &Pose, matrix: &Mat4, sight: &Sight) -> Result<(MeshData, bool)> {
        let (mesh, model) = (&stock.meshes[number as usize], &stock.model);
        let (palette, bones, bone_count) = self.palette(c, stock, mesh, entity, pose)?;
        let weights = model.rig.weights(&mesh.part, pose);
        let half_size = (mesh.part.vertex_count as u64 * 24).next_multiple_of(16);
        let key = (entity.index, number);
        let fits = |b: &Bent| b.generation == entity.generation && b.version == model.version && b.vertices == mesh.data.vertices;
        if self.list.get(&key).is_none_or(|b| !fits(b)) {
            if let Some(old) = self.list.remove(&key) {
                c.gpu.destroy_buffer(&old.buffer);
            }
            let buffer = c.gpu.buffer(half_size * 3 + mesh.part.cluster_count as u64 * 16, Memory::Gpu)?;
            let new = Bent { generation: entity.generation, version: model.version, buffer, vertices: mesh.data.vertices, half: 0, bent: [0; 2], pose: 0, weights: Vec::new(), hit_pose: None, is_seen: true };
            self.list.insert(key, new);
        }
        let (whole, unit) = around(mesh.sphere, self.palettes.get(&(entity.index, mesh.part.skin_index)).map_or(&[], |p| &p.bones));
        let size = [matrix.x, matrix.y, matrix.z].iter().map(|a| a.xyz().length()).fold(0.0, f32::max);
        let middle = matrix.point(whole.xyz()).xyz();
        let finest = sight.finest(middle, whole.w * size) / (size * unit).max(1e-6);
        let patience = if mesh.structure.is_some() { self.patience((middle - sight.eye).length()) } else { 1 };
        // Rays always need theirs, here or in a copy of their own.
        let finest = if patience == 1 { finest.min(mesh.data.ray_error) } else { finest };
        let needed = mesh.needed(finest);
        let is_turn = (self.turn + entity.index) % patience == 0;

        let Some(bent) = self.list.get_mut(&key) else { return Err("no room for a bent mesh".into()) };
        bent.is_seen = true;
        let (hit, spheres) = (bent.buffer.address + half_size * 2, bent.buffer.address + half_size * 3);
        let is_new = bent.bent[bent.half as usize] < needed || bent.pose != palette || bent.weights != weights;
        let is_late = patience > 1 && (bent.hit_pose.is_none() || is_turn && bent.hit_pose != Some(palette) || bent.weights != weights);
        let offsets = if (is_new || is_late) && weights.iter().any(|w| *w != 0.0) {
            mix(&mut self.offsets, stock, mesh, weights);
            c.data(&self.offsets)?
        } else {
            0
        };
        let push = |to: u64, count: u32| BendPush { from: mesh.data.vertices, joints: mesh.joints, weights: mesh.weights, bones, offsets, to, count, bone_count };
        if is_late {
            bent.hit_pose = Some(palette);
            self.jobs.push((push(hit, mesh.needed(mesh.data.ray_error)), None));
        }
        // Whoever comes near may stand still from now on, and rays have to know how.
        let comes_near = patience == 1 && bent.hit_pose.take().is_some();
        if is_new {
            bent.half = 1 - bent.half;
            bent.bent[bent.half as usize] = needed;
            bent.pose = palette;
            bent.weights.clear();
            bent.weights.extend_from_slice(weights);
            let to = bent.buffer.address + bent.half * half_size;
            self.jobs.push((
                push(to, needed),
                Some(SpherePush { clusters: mesh.data.clusters, corners: mesh.data.corners, vertices: to, to: spheres, count: mesh.part.cluster_count, finest }),
            ));
        }
        // Where it was in the last picture, unless that had too few of the vertices.
        let has_before = is_new && bent.bent[1 - bent.half as usize] >= needed;
        let before = if has_before { 1 - bent.half } else { bent.half };
        let [vertices, before] = [bent.half, before].map(|half| bent.buffer.address + half * half_size);
        Ok((MeshData { vertices, before, spheres, whole, unit, ray_error: mesh.data.ray_error * unit, rest: mesh.data.vertices, hits: if patience > 1 { hit } else { vertices }, ..mesh.data }, if patience > 1 { is_late } else { is_new || comes_near }))
    }

    /// Before anything reads the vertices.
    pub fn run(&mut self, c: &mut Commands, book: &Book) -> Result<()> {
        self.turn = self.turn.wrapping_add(1);
        let mut gone = Vec::new();
        self.list.retain(|_, b| {
            let stays = std::mem::take(&mut b.is_seen);
            if !stays {
                gone.push(b.buffer);
            }
            stays
        });
        gone.iter().for_each(|b| c.gpu.destroy_buffer(b));
        self.palettes.retain(|_, p| std::mem::take(&mut p.is_seen));
        if self.jobs.is_empty() {
            return Ok(());
        }
        let (bend, spheres) = (book.get("render/bend.comp")?, book.get("render/spheres.comp")?);
        for (job, _) in &self.jobs {
            c.dispatch(&bend, job, [job.count.div_ceil(64), 1, 1]);
        }
        c.barrier(Commands::COMPUTE, Commands::COMPUTE | Commands::RAYS);
        for job in self.jobs.iter().filter_map(|j| j.1.as_ref()) {
            c.dispatch(&spheres, job, [job.count.div_ceil(64), 1, 1]);
        }
        c.barrier(Commands::COMPUTE, Commands::COMPUTE | Commands::RASTER);
        self.jobs.clear();
        Ok(())
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.list.values().for_each(|b| gpu.destroy_buffer(&b.buffer));
    }
}

/// How far each vertex is moved by all weights together.
fn mix(out: &mut Vec<[Vec3; 2]>, stock: &Stock, mesh: &Mesh, weights: &[f32]) {
    let (m, part) = (&stock.model.cooked, &mesh.part);
    out.clear();
    out.resize(part.vertex_count as usize, [Vec3::ZERO; 2]);
    for (k, w) in weights.iter().enumerate().filter(|w| *w.1 != 0.0) {
        let morph = m.morphs()[part.morph_first as usize + k];
        let deltas: &[CookedMorphDelta] = &m.morph_deltas()[morph.delta_first as usize..(morph.delta_first + morph.delta_count) as usize];
        for d in deltas {
            if let Some([place, normal]) = out.get_mut((d.vertex_id - part.vertex_first) as usize) {
                *place += Vec3::from_array(d.dpos) * *w;
                *normal += Vec3::from_array(d.dnorm) * *w;
            }
        }
    }
}

/// About where the bent mesh is, and how large the bones make it. Decides only how fine it has to be.
fn around(sphere: Vec4, bones: &[Mat4]) -> (Vec4, f32) {
    if bones.is_empty() {
        return (sphere, 1.0);
    }
    let (mut middle, mut size) = (Vec3::ZERO, 0.0f32);
    for b in bones {
        middle += b.point(sphere.xyz()).xyz();
        size = size.max(b.x.xyz().length()).max(b.y.xyz().length()).max(b.z.xyz().length());
    }
    ((middle / bones.len() as f32).extend(sphere.w * size), size)
}
