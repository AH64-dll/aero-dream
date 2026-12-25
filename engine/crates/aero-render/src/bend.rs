//! Copies of meshes that bones and weights have bent, one for each thing that is seen. The GPU makes them.
use crate::book::Book;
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
    /// What they follow from.
    pose: Vec<Mat4>,
    weights: Vec<f32>,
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
    pad: u32,
}

#[derive(Default)]
pub(crate) struct Bends {
    list: BTreeMap<(u32, u32), Bent>,
    jobs: Vec<(BendPush, SpherePush)>,
    palette: Vec<Mat4>,
    offsets: Vec<[Vec3; 2]>,
}

impl Bends {
    /// The mesh as this thing has it now, and whether that is new.
    pub fn add(&mut self, c: &mut Commands, stock: &Stock, number: u32, entity: Entity, pose: &Pose) -> Result<(MeshData, bool)> {
        let (mesh, model) = (&stock.meshes[number as usize], &stock.model);
        let has_bones = model.rig.palette(&model.cooked, &mesh.part, pose, &mut self.palette);
        let weights = model.rig.weights(&mesh.part, pose);
        let count = mesh.part.vertex_count;
        let half_size = (count as u64 * 24).next_multiple_of(16);
        let key = (entity.index, number);
        let fits = |b: &Bent| b.generation == entity.generation && b.version == model.version && b.vertices == mesh.data.vertices;
        if self.list.get(&key).is_none_or(|b| !fits(b)) {
            if let Some(old) = self.list.remove(&key) {
                c.gpu.destroy_buffer(&old.buffer);
            }
            let buffer = c.gpu.buffer(half_size * 2 + mesh.part.cluster_count as u64 * 16, Memory::Gpu)?;
            let new = Bent { generation: entity.generation, version: model.version, buffer, vertices: mesh.data.vertices, half: 2, pose: Vec::new(), weights: Vec::new(), is_seen: true };
            self.list.insert(key, new);
        }
        let Some(bent) = self.list.get_mut(&key) else { return Err("no room for a bent mesh".into()) };
        bent.is_seen = true;
        let spheres = bent.buffer.address + half_size * 2;
        let (is_first, is_new) = (bent.half == 2, bent.half == 2 || bent.pose != self.palette || bent.weights != weights);
        let old = if is_first { 0 } else { bent.half };
        if is_new {
            bent.half = if is_first { 0 } else { 1 - bent.half };
            bent.pose.clone_from(&self.palette);
            bent.weights.clear();
            bent.weights.extend_from_slice(weights);
        }
        let vertices = bent.buffer.address + bent.half * half_size;
        if is_new {
            let offsets = if weights.iter().any(|w| *w != 0.0) {
                mix(&mut self.offsets, stock, mesh, weights);
                c.data(&self.offsets)?
            } else {
                0
            };
            let bones = if has_bones { c.data(&self.palette)? } else { 0 };
            self.jobs.push((
                BendPush { from: mesh.data.vertices, joints: mesh.joints, weights: mesh.weights, bones, offsets, to: vertices, count, bone_count: if has_bones { self.palette.len() as u32 } else { 0 } },
                SpherePush { clusters: mesh.data.clusters, corners: mesh.data.corners, vertices, to: spheres, count: mesh.part.cluster_count, pad: 0 },
            ));
        }
        let (whole, unit) = around(mesh.sphere, if has_bones { &self.palette } else { &[] });
        let before = bent.buffer.address + old * half_size;
        Ok((MeshData { vertices, before, spheres, whole, unit, ray_error: mesh.data.ray_error * unit, ..mesh.data }, is_new))
    }

    /// Before anything reads the vertices.
    pub fn run(&mut self, c: &mut Commands, book: &Book) -> Result<()> {
        let mut gone = Vec::new();
        self.list.retain(|_, b| {
            let stays = std::mem::take(&mut b.is_seen);
            if !stays {
                gone.push(b.buffer);
            }
            stays
        });
        gone.iter().for_each(|b| c.gpu.destroy_buffer(b));
        if self.jobs.is_empty() {
            return Ok(());
        }
        let (bend, spheres) = (book.get("render/bend.comp")?, book.get("render/spheres.comp")?);
        for (job, _) in &self.jobs {
            c.dispatch(&bend, job, [job.count.div_ceil(64), 1, 1]);
        }
        c.barrier(Commands::COMPUTE, Commands::COMPUTE | Commands::RAYS);
        for (_, job) in &self.jobs {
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
