//! Models on the GPU: triangles in clusters that are culled one by one, and what rays hit.
use crate::data::MeshData;
use crate::library::Loaded;
use crate::Result;
use aero_assets::{CookedModelData, CookedPart, PictureFile, NONE_U32};
use aero_cluster::{Cluster, Vertex};
use aero_gpu::{Buffer, Commands, Geometry, Memory, Structure};
use aero_math::Vec4;
use std::rc::Rc;

/// Rays need fewer triangles than eyes.
const MOST_RAY_TRIANGLES: usize = 20_000;

/// The triangles of the finest version that has no more than `most`, or of the coarsest there is, and its error.
fn for_rays(m: &CookedModelData, part: &CookedPart, most: usize) -> (Vec<[u32; 3]>, f32) {
    let clusters = clusters(m, part);
    let mut errors: Vec<f32> = clusters.iter().map(|c| c.own_error).collect();
    errors.sort_unstable_by(f32::total_cmp);
    errors.dedup();
    let has = |c: &Cluster, e: f32| c.own_error <= e && c.above_error > e;
    let count = |e: f32| clusters.iter().filter(|c| has(c, e)).map(|c| c.triangles as usize).sum::<usize>();
    let first = errors.partition_point(|e| count(*e) > most).min(errors.len().saturating_sub(1));
    let error = errors.get(first).copied().unwrap_or(0.0);
    let mut out = Vec::new();
    for c in clusters.iter().filter(|c| has(c, error)) {
        for t in 0..c.triangles {
            let packed = m.triangles()[(c.first_triangle + t) as usize];
            out.push([0, 8, 16].map(|shift| m.corners()[(c.first_vertex + (packed >> shift & 255)) as usize] - part.vertex_first));
        }
    }
    (out, error)
}

fn clusters<'a>(m: &'a CookedModelData, part: &CookedPart) -> &'a [Cluster] {
    &m.clusters()[part.cluster_first as usize..(part.cluster_first + part.cluster_count) as usize]
}

/// Triangles with one material that move as one, or with bones.
pub(crate) struct Mesh {
    pub data: MeshData,
    pub part: CookedPart,
    pub ray_count: u32,
    pub structure: Option<Structure>,
    /// Where its joints and weights are, or 0.
    pub joints: u64,
    pub weights: u64,
    pub sphere: Vec4,
}

impl Mesh {
    /// Its triangles for rays, with these vertices.
    pub fn geometry(&self, vertices: u64) -> Geometry {
        let stride = std::mem::size_of::<Vertex>() as u32;
        Geometry::Triangles { vertices, stride, vertex_count: self.part.vertex_count, corners: self.data.rays, count: self.ray_count }
    }

    pub fn bends(&self) -> bool {
        self.joints != 0 && self.part.skin_index != NONE_U32 || self.part.morph_count != 0
    }
}

/// One version of a model.
pub(crate) struct Stock {
    pub model: Rc<Loaded>,
    pub meshes: Vec<Mesh>,
    /// The pictures of each material, as soon as somebody asked.
    pub pictures: Vec<Option<[PictureFile; 4]>>,
    buffer: Buffer,
}

impl Stock {
    pub fn upload(c: &mut Commands, model: Rc<Loaded>) -> Result<Stock> {
        fn bytes<T>(all: &[T]) -> u64 {
            (all.len() * std::mem::size_of::<T>()) as u64
        }
        let m = &model.cooked;
        // Every part counts its vertices from its own first one, so that bent copies need room for nothing else.
        let mut corners = m.corners().to_vec();
        let mut rays: Vec<[u32; 3]> = Vec::new();
        let mut made = Vec::with_capacity(m.part_count());
        for part in m.parts() {
            let (list, error) = for_rays(m, part, MOST_RAY_TRIANGLES);
            made.push((rays.len() as u64, list.len() as u32, error));
            rays.extend(list);
            for c in clusters(m, part).iter().filter(|c| c.vertices > 0 && part.vertex_first > 0) {
                corners[c.first_vertex as usize..(c.first_vertex + c.vertices) as usize].iter_mut().for_each(|v| *v -= part.vertex_first);
            }
        }
        let sizes = [
            bytes(m.vertices()), bytes(m.clusters()), bytes(&corners), bytes(m.triangles()),
            bytes(&rays), bytes(m.colors()), bytes(m.joints()), bytes(m.weights()),
        ];
        let mut starts = [0u64; 8];
        let mut size = 0u64;
        for (start, bytes) in starts.iter_mut().zip(sizes) {
            *start = size.next_multiple_of(16);
            size = *start + bytes;
        }
        let buffer = c.gpu.buffer(size.max(16), Memory::Gpu)?;
        let room = c.room(size)?;
        room.write(starts[0], m.vertices());
        room.write(starts[1], m.clusters());
        room.write(starts[2], &corners);
        room.write(starts[3], m.triangles());
        room.write(starts[4], &rays);
        room.write(starts[5], m.colors());
        room.write(starts[6], m.joints());
        room.write(starts[7], m.weights());
        c.copy(&room, &buffer, 0);
        c.barrier(Commands::COPY, Commands::ALL);
        let at = |i: usize, first: u32, each: u64| if sizes[i] == 0 { 0 } else { buffer.address + starts[i] + first as u64 * each };
        let mut meshes = Vec::with_capacity(m.part_count());
        for (part, (first_ray, ray_count, ray_error)) in m.parts().iter().zip(made) {
            let all = &m.vertices()[part.vertex_first as usize..(part.vertex_first + part.vertex_count) as usize];
            let bounds = all.iter().fold(aero_math::Aabb::EMPTY, |b, v| aero_math::Aabb { min: b.min.min(v.position), max: b.max.max(v.position) });
            let sphere = bounds.center().extend(bounds.half().length());
            let vertices = at(0, part.vertex_first, 24);
            let data = MeshData {
                vertices,
                before: vertices,
                clusters: at(1, part.cluster_first, 88),
                corners: at(2, 0, 4),
                triangles: at(3, 0, 4),
                rays: at(4, first_ray as u32, 12),
                colors: at(5, part.vertex_first, 4),
                ray_error,
                whole: sphere,
                top: match clusters(m, part) {
                    [.., last] if last.above_error == f32::MAX && clusters(m, part).iter().filter(|c| c.above_error == f32::MAX).count() == 1 => part.cluster_count - 1,
                    _ => NONE_U32,
                },
                unit: 1.0,
                is_sided: all.iter().all(|v| [v.uv.x, v.uv.y].iter().all(|u| *u == 0.0 || *u == 1.0)) as u32,
                ..Default::default()
            };
            meshes.push(Mesh { data, part: *part, ray_count, structure: None, joints: at(6, part.vertex_first, 8), weights: at(7, part.vertex_first, 8), sphere });
        }
        if c.gpu.has_ray_query {
            let has_some = |mesh: &&mut Mesh| mesh.ray_count > 0;
            let list: Vec<_> = meshes.iter_mut().filter(has_some).map(|mesh| mesh.geometry(mesh.data.vertices)).collect();
            let made = c.build_set(&list)?;
            for (mesh, structure) in meshes.iter_mut().filter(has_some).zip(made) {
                mesh.structure = Some(structure);
            }
        }
        let pictures = vec![None; m.material_count()];
        Ok(Stock { meshes, pictures, buffer, model })
    }

    pub fn destroy(self, gpu: &mut aero_gpu::Gpu) {
        for structure in self.meshes.iter().filter_map(|m| m.structure) {
            gpu.destroy_structure(structure);
        }
        gpu.destroy_buffer(&self.buffer);
    }
}
